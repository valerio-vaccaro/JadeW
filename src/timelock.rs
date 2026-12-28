//! Wallet timelocks: the miniscript fragments, the consensus rules that
//! decide when a coin can be spent, and release time estimates.
//!
//! Block locks compare with the height of the next block. Time locks compare
//! with the median time past (MTP, BIP113) of the chain tip, which normally
//! runs about one hour behind the wall clock.

use anyhow::{anyhow, bail, Context, Result};

/// Values below this are block heights in `after()`, the rest are Unix times.
pub const LOCKTIME_THRESHOLD: u32 = 500_000_000;
/// Miniscript only allows `after()` and `older()` values below 2^31.
const MAX_ABSOLUTE: u32 = 0x7fff_ffff;
/// Bit that marks an `older()` value as time based (BIP68).
const SEQUENCE_TIME_FLAG: u32 = 1 << 22;
/// Relative time locks count in units of 512 seconds (BIP68).
pub const RELATIVE_TIME_UNIT: u64 = 512;
/// Average time between blocks, for estimates.
const BLOCK_SECS: u64 = 600;
/// Typical distance between the wall clock and the MTP, for estimates.
const MTP_LAG_SECS: u64 = 3600;

/// A lock on every coin of a wallet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Timelock {
    /// Spendable after this block height.
    AbsoluteHeight(u32),
    /// Spendable after this Unix time (seconds).
    AbsoluteTime(u32),
    /// Each coin is spendable this many blocks after it confirmed.
    RelativeBlocks(u16),
    /// Each coin is spendable this many 512-second units after it confirmed.
    RelativeTime(u16),
}

impl Timelock {
    pub fn absolute_height(height: u32) -> Result<Self> {
        if height == 0 || height >= LOCKTIME_THRESHOLD {
            bail!("block height must be between 1 and {}", LOCKTIME_THRESHOLD - 1);
        }
        Ok(Self::AbsoluteHeight(height))
    }

    pub fn absolute_time(epoch: u64) -> Result<Self> {
        if epoch < LOCKTIME_THRESHOLD as u64 || epoch > MAX_ABSOLUTE as u64 {
            bail!("time must be between {LOCKTIME_THRESHOLD} (1985) and {MAX_ABSOLUTE} (2038) as epoch seconds");
        }
        Ok(Self::AbsoluteTime(epoch as u32))
    }

    pub fn relative_blocks(blocks: u32) -> Result<Self> {
        match u16::try_from(blocks) {
            Ok(n) if n > 0 => Ok(Self::RelativeBlocks(n)),
            _ => bail!("relative lock must be between 1 and 65535 blocks"),
        }
    }

    /// Rounds up to the next 512-second unit, so a lock is never shorter
    /// than asked for.
    pub fn relative_seconds(secs: u64) -> Result<Self> {
        match u16::try_from(secs.div_ceil(RELATIVE_TIME_UNIT)) {
            Ok(n) if n > 0 => Ok(Self::RelativeTime(n)),
            _ => bail!("relative lock must be between 1 second and 388 days"),
        }
    }

    pub fn is_relative(&self) -> bool {
        matches!(self, Self::RelativeBlocks(_) | Self::RelativeTime(_))
    }

    fn opcode_and_value(&self) -> (&'static str, u32) {
        match *self {
            Self::AbsoluteHeight(n) | Self::AbsoluteTime(n) => ("after", n),
            Self::RelativeBlocks(n) => ("older", n as u32),
            Self::RelativeTime(n) => ("older", SEQUENCE_TIME_FLAG | n as u32),
        }
    }

    /// Miniscript fragment, such as `after(900000)` or `older(144)`.
    pub fn fragment(&self) -> String {
        let (op, value) = self.opcode_and_value();
        format!("{op}({value})")
    }

    /// The fragment in a form that suits file names.
    pub fn slug(&self) -> String {
        let (op, value) = self.opcode_and_value();
        format!("{op}-{value}")
    }

    /// Inverse of [`Timelock::fragment`]. Only accepts what it produces.
    pub fn parse_fragment(text: &str) -> Result<Self> {
        let parse = || -> Option<Result<Self>> {
            let (op, rest) = text.split_once('(')?;
            let value: u32 = rest.strip_suffix(')')?.parse().ok()?;
            Some(match op {
                "after" if value < LOCKTIME_THRESHOLD => Self::absolute_height(value),
                "after" => Self::absolute_time(value as u64),
                "older" if value & SEQUENCE_TIME_FLAG != 0 => {
                    Self::relative_seconds((value ^ SEQUENCE_TIME_FLAG) as u64 * RELATIVE_TIME_UNIT)
                }
                "older" => Self::relative_blocks(value),
                _ => return None,
            })
        };
        parse().ok_or_else(|| anyhow!("unsupported timelock: {text}"))?
    }

    pub fn describe(&self) -> String {
        match *self {
            Self::AbsoluteHeight(h) => format!("locked until block {h}"),
            Self::AbsoluteTime(t) => format!("locked until {}", format_unix_time(t as u64)),
            Self::RelativeBlocks(n) => format!("each coin locked for {n} blocks after it confirms"),
            Self::RelativeTime(n) => format!(
                "each coin locked for {} after it confirms",
                format_duration(n as u64 * RELATIVE_TIME_UNIT)
            ),
        }
    }

    /// What the chain must reach before a coin can be spent. `None` when a
    /// relative lock has not started, because the coin is unconfirmed.
    pub fn need(&self, confirmed: Option<Confirmation>) -> Option<Need> {
        Some(match *self {
            // A transaction is final in a block when nLockTime < block height,
            // and the next block has height tip + 1.
            Self::AbsoluteHeight(h) => Need { height: h, mtp: 0 },
            // Final when nLockTime < MTP of the tip.
            Self::AbsoluteTime(t) => Need { height: 0, mtp: t as u64 + 1 },
            // BIP68: the spending block must be at height confirmed + n.
            Self::RelativeBlocks(n) => Need { height: confirmed?.height + n as u32 - 1, mtp: 0 },
            // BIP68: counted from the MTP of the block before the coin's block.
            Self::RelativeTime(n) => Need {
                height: 0,
                mtp: confirmed?.start_mtp + n as u64 * RELATIVE_TIME_UNIT,
            },
        })
    }
}

/// Where a coin confirmed.
#[derive(Clone, Copy, Debug)]
pub struct Confirmation {
    pub height: u32,
    /// MTP of the block before the one that holds the coin. The time of the
    /// coin's own block is always later, so it is a safe stand-in.
    pub start_mtp: u64,
}

/// Chain tip that makes a coin spendable in the next block. Zero means no
/// requirement.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Need {
    pub height: u32,
    pub mtp: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ChainTip {
    pub height: u32,
    /// `None` when unknown, which keeps time-locked coins locked.
    pub mtp: Option<u64>,
    /// Wall clock time when this tip was read.
    pub seen_at: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CoinStatus {
    Spendable,
    /// Locked. `estimate` is the Unix time when it should become spendable.
    Locked { reason: String, estimate: u64 },
    /// The relative lock starts once the coin confirms.
    AwaitingConfirmation,
}

impl CoinStatus {
    pub fn is_spendable(&self) -> bool {
        *self == Self::Spendable
    }
}

impl Need {
    pub fn status(&self, tip: &ChainTip) -> CoinStatus {
        let mut reasons = Vec::new();
        let mut estimate = 0;
        if tip.height < self.height {
            let left = self.height - tip.height;
            reasons.push(format!("{left} more block{}", if left == 1 { "" } else { "s" }));
            estimate = tip.seen_at.saturating_add(left as u64 * BLOCK_SECS);
        }
        if self.mtp > 0 && tip.mtp.is_none_or(|mtp| mtp < self.mtp) {
            let at = match tip.mtp {
                Some(mtp) => tip.seen_at + (self.mtp - mtp),
                None => (self.mtp + MTP_LAG_SECS).max(tip.seen_at),
            };
            reasons.push(format!("chain time {}", format_unix_time(self.mtp)));
            estimate = estimate.max(at);
        }
        if reasons.is_empty() {
            CoinStatus::Spendable
        } else {
            CoinStatus::Locked { reason: format!("needs {}", reasons.join(" and ")), estimate }
        }
    }
}

// ---------- text ----------

/// Format a Unix timestamp (seconds) as `YYYY-MM-DD HH:MM UTC`.
/// Pure date arithmetic, so no date/time crate is needed.
pub fn format_unix_time(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let (hour, minute) = (tod / 3600, (tod % 3600) / 60);
    // Civil-from-days algorithm (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// Two largest units, such as `3d 4h` or `12m`.
pub fn format_duration(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    match (d, h, m) {
        (0, 0, 0) => "less than 1m".to_string(),
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// Epoch seconds, or a UTC date as `YYYY-MM-DD` or `YYYY-MM-DD HH:MM`.
pub fn parse_time(text: &str) -> Result<u64> {
    let text = text.trim();
    if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()) {
        return text.parse().context("epoch time is too large");
    }
    let bad = || anyhow!("use epoch seconds, or a UTC date as YYYY-MM-DD HH:MM");
    let text = text.strip_suffix("UTC").unwrap_or(text).trim();
    let (date, time) = text.split_once([' ', 'T']).unwrap_or((text, "00:00"));
    let numbers = |s: &str, sep: char| -> Option<Vec<i64>> {
        s.trim().split(sep).map(|p| p.parse::<u32>().ok().map(i64::from)).collect()
    };
    let (date, time) = (numbers(date, '-').ok_or_else(bad)?, numbers(time, ':').ok_or_else(bad)?);
    let ([year, month, day], [hour, minute]) = (&date[..], &time[..]) else {
        return Err(bad());
    };
    let (year, month, day, hour, minute) = (*year, *month, *day, *hour, *minute);
    if !(1970..=9999).contains(&year) || hour > 23 || minute > 59 {
        return Err(bad());
    }
    // Days-from-civil algorithm (Howard Hinnant).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let secs = (days * 86_400 + hour * 3600 + minute * 60) as u64;
    // Reject dates that do not exist, such as 2027-02-30.
    if !format_unix_time(secs).starts_with(&format!("{year:04}-{month:02}-{day:02} ")) {
        return Err(bad());
    }
    Ok(secs)
}

/// Seconds, or a duration such as `90d`, `2w` or `1d 12h`.
pub fn parse_duration(text: &str) -> Result<u64> {
    let bad = || anyhow!("use seconds, or a duration such as 90d, 12h or 1d 12h");
    let mut total: u64 = 0;
    for part in text.split_whitespace() {
        let digits = part.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let unit = match &part[digits.len()..] {
            "" | "s" => 1,
            "m" => 60,
            "h" => 3600,
            "d" => 86_400,
            "w" => 604_800,
            _ => return Err(bad()),
        };
        let n: u64 = digits.parse().map_err(|_| bad())?;
        total = n.checked_mul(unit).and_then(|s| total.checked_add(s)).ok_or_else(bad)?;
    }
    if total == 0 {
        return Err(bad());
    }
    Ok(total)
}

/// Timelock choices in the new wallet form.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LockMode {
    None,
    AbsoluteHeight,
    AbsoluteTime,
    RelativeBlocks,
    RelativeTime,
}

impl LockMode {
    pub fn is_absolute(self) -> bool {
        matches!(self, LockMode::AbsoluteHeight | LockMode::AbsoluteTime)
    }

    pub fn is_relative(self) -> bool {
        matches!(self, LockMode::RelativeBlocks | LockMode::RelativeTime)
    }

    pub fn hint(self) -> &'static str {
        match self {
            LockMode::None => "",
            LockMode::AbsoluteHeight => "Block height, e.g. 1000000",
            LockMode::AbsoluteTime => "Epoch, or 2027-12-31 12:00",
            LockMode::RelativeBlocks => "Blocks, 1 to 65535",
            LockMode::RelativeTime => "Seconds, or 90d, 12h",
        }
    }

    pub fn parse(self, text: &str) -> Result<Option<Timelock>> {
        let number = || text.trim().parse::<u32>().map_err(|_| anyhow!("enter a whole number"));
        Ok(Some(match self {
            LockMode::None => return Ok(None),
            LockMode::AbsoluteHeight => Timelock::absolute_height(number()?)?,
            LockMode::AbsoluteTime => Timelock::absolute_time(parse_time(text)?)?,
            LockMode::RelativeBlocks => Timelock::relative_blocks(number()?)?,
            LockMode::RelativeTime => Timelock::relative_seconds(parse_duration(text)?)?,
        }))
    }
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Estimated release as a date and the time left.
pub fn release_text(estimate: u64, now: u64) -> String {
    if estimate <= now {
        "any time now, sync to check".to_string()
    } else {
        format!("~{} (in about {})", format_unix_time(estimate), format_duration(estimate - now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tip(height: u32, mtp: Option<u64>) -> ChainTip {
        ChainTip { height, mtp, seen_at: 2_000_000_000 }
    }

    #[test]
    fn fragments_round_trip() {
        for (lock, text) in [
            (Timelock::absolute_height(900_000).unwrap(), "after(900000)"),
            (Timelock::absolute_time(1_800_000_000).unwrap(), "after(1800000000)"),
            (Timelock::relative_blocks(144).unwrap(), "older(144)"),
            // 1 day = 168.75 units, rounded up to 169.
            (Timelock::relative_seconds(86_400).unwrap(), "older(4194473)"),
        ] {
            assert_eq!(lock.fragment(), text);
            assert_eq!(Timelock::parse_fragment(text).unwrap(), lock);
        }
        for bad in ["after(0)", "older(0)", "older(65536)", "older(4194304)", "after(2147483648)", "after(1", "pk(1)", ""] {
            assert!(Timelock::parse_fragment(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn limits_are_enforced() {
        assert!(Timelock::absolute_height(0).is_err());
        assert!(Timelock::absolute_height(500_000_000).is_err());
        assert!(Timelock::absolute_time(499_999_999).is_err());
        assert!(Timelock::absolute_time(1 << 31).is_err());
        assert!(Timelock::relative_blocks(65_536).is_err());
        assert!(Timelock::relative_seconds(65_535 * 512).is_ok());
        assert!(Timelock::relative_seconds(65_535 * 512 + 1).is_err());
    }

    #[test]
    fn block_locks_open_at_the_exact_height() {
        let need = Timelock::AbsoluteHeight(1000).need(None).unwrap();
        assert!(!need.status(&tip(999, None)).is_spendable());
        assert!(need.status(&tip(1000, None)).is_spendable());

        // Confirmed at 100 with older(10): can be mined in block 110.
        let conf = Confirmation { height: 100, start_mtp: 0 };
        let need = Timelock::RelativeBlocks(10).need(Some(conf)).unwrap();
        assert_eq!(
            need.status(&tip(108, None)),
            CoinStatus::Locked { reason: "needs 1 more block".into(), estimate: 2_000_000_600 }
        );
        assert!(need.status(&tip(109, None)).is_spendable());
    }

    #[test]
    fn time_locks_use_median_time_past() {
        let need = Timelock::AbsoluteTime(1_999_999_000).need(None).unwrap();
        // The wall clock is past the lock, but the chain is not.
        assert_eq!(
            match need.status(&tip(1, Some(1_999_998_001))) {
                CoinStatus::Locked { estimate, .. } => estimate,
                other => panic!("{other:?}"),
            },
            2_000_001_000
        );
        assert!(!need.status(&tip(1, Some(1_999_999_000))).is_spendable());
        assert!(need.status(&tip(1, Some(1_999_999_001))).is_spendable());
        // Unknown chain time never unlocks.
        assert!(!need.status(&tip(1, None)).is_spendable());

        let conf = Confirmation { height: 1, start_mtp: 1_000 };
        let need = Timelock::RelativeTime(2).need(Some(conf)).unwrap();
        assert!(!need.status(&tip(1, Some(2_023))).is_spendable());
        assert!(need.status(&tip(1, Some(2_024))).is_spendable());
    }

    #[test]
    fn relative_locks_wait_for_confirmation() {
        assert_eq!(Timelock::RelativeBlocks(1).need(None), None);
        assert_eq!(Timelock::RelativeTime(1).need(None), None);
    }

    #[test]
    fn times_parse_as_epoch_or_date() {
        assert_eq!(parse_time(" 1700000000 ").unwrap(), 1_700_000_000);
        assert_eq!(parse_time("2023-11-14 22:13").unwrap(), 1_699_999_980);
        assert_eq!(parse_time("1970-01-02").unwrap(), 86_400);
        assert_eq!(parse_time("2028-02-29T00:00").unwrap(), 1_835_395_200);
        for t in [0, 951_782_400, 1_835_395_200, 2_147_483_640] {
            assert_eq!(parse_time(&format_unix_time(t)).unwrap(), t / 60 * 60);
        }
        for bad in ["", "tomorrow", "2027-02-30", "2027-13-01", "2027-00-10", "2027-01-01 24:00", "2027-01", "-5"] {
            assert!(parse_time(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn durations_parse() {
        assert_eq!(parse_duration("90d").unwrap(), 7_776_000);
        assert_eq!(parse_duration("1d 12h").unwrap(), 129_600);
        assert_eq!(parse_duration("3600").unwrap(), 3600);
        for bad in ["", "0", "d", "5y", "1.5d", "-1d", "99999999999999999999w"] {
            assert!(parse_duration(bad).is_err(), "{bad}");
        }
        assert_eq!(format_duration(273_600), "3d 4h");
        assert_eq!(format_duration(30), "less than 1m");
    }
}
