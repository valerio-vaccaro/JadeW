package io.github.valerio_vaccaro.jadewallet

/** The Rust library, see android/rust/src/lib.rs. Commands and events are JSON. */
object Native {
    init {
        System.loadLibrary("jadewallet")
    }

    @JvmStatic external fun start(home: String)
    /** Returns an error message or null. The library takes over [fd]; -1 for none. */
    @JvmStatic external fun send(command: String, fd: Int): String?
    @JvmStatic external fun poll(millis: Int): String?
    @JvmStatic external fun demo(): String
    @JvmStatic external fun options(): String
    @JvmStatic external fun check(form: String): String
    /** Sats, or -1 when [amount] is not valid. */
    @JvmStatic external fun parseBtc(amount: String): Long
    @JvmStatic external fun feeOk(fee: String): Boolean
    @JvmStatic external fun formatBtc(sat: Long): String
    @JvmStatic external fun formatTime(secs: Long): String
    @JvmStatic external fun releaseText(estimate: Long): String
    @JvmStatic external fun qr(content: String): String?
}
