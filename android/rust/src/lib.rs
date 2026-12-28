//! JNI bridge: the Android app talks to the same worker as the desktop app.
//!
//! Commands and events cross as JSON text. `bridge.rs` has the conversion and
//! no JNI, so it is tested on any computer.

mod bridge;

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint, jlong, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use std::os::fd::{FromRawFd, OwnedFd};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use jade_wallet::timelock::{release_text, unix_now};
use jade_wallet::wallet::{format_btc, format_unix_time, parse_btc_amount};
use jade_wallet::worker::{spawn_worker, Command, Event};

/// One worker for the life of the process, also across activities.
struct Engine {
    commands: Mutex<Sender<Command>>,
    events: Mutex<Receiver<Event>>,
}

static ENGINE: OnceLock<Engine> = OnceLock::new();

fn text(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

/// A Java string, or null for `None`.
fn java(env: &JNIEnv, s: Option<String>) -> jstring {
    s.and_then(|s| env.new_string(s).ok()).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

/// Start the worker. `home` is the app's private folder, for the wallet files.
#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_start(mut env: JNIEnv, _: JClass, home: JString) {
    let home = text(&mut env, &home);
    ENGINE.get_or_init(|| {
        // Android sets no useful HOME. No other thread of this library runs yet.
        std::env::set_var("HOME", home);
        let (commands, events, _) = spawn_worker();
        Engine { commands: Mutex::new(commands), events: Mutex::new(events) }
    });
}

/// Send a command. `fd` is a connected stream socket to a USB Jade, which this
/// call takes over, or -1. Returns an error message, or null.
#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_send(mut env: JNIEnv, _: JClass, command: JString, fd: jint) -> jstring {
    // SAFETY: the caller detached this descriptor, so nothing else owns it.
    let usb = (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) });
    let command = text(&mut env, &command);
    let result = bridge::command(&command, usb.map(Into::into)).and_then(|command| {
        let engine = ENGINE.get().ok_or_else(|| anyhow::anyhow!("the wallet is not started"))?;
        let commands = engine.commands.lock().map_err(|_| anyhow::anyhow!("the wallet stopped"))?;
        commands.send(command).map_err(|_| anyhow::anyhow!("the wallet stopped, restart the app"))
    });
    java(&env, result.err().map(|e| format!("{e:#}")))
}

/// Wait for the next event. Null when none came in time.
#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_poll(env: JNIEnv, _: JClass, millis: jint) -> jstring {
    let timeout = Duration::from_millis(millis.max(0) as u64);
    let event = ENGINE.get().and_then(|engine| {
        let events = engine.events.lock().ok()?;
        match events.recv_timeout(timeout) {
            Ok(event) => Some(event),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                // Do not let the caller spin.
                std::thread::sleep(timeout);
                None
            }
        }
    });
    java(&env, event.map(|e| bridge::event(&e).to_string()))
}

/// Events with sample data, as a JSON array.
#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_demo(env: JNIEnv, _: JClass) -> jstring {
    java(&env, Some(bridge::demo().to_string()))
}

/// Check the settings of a new wallet, a server or a TCP address.
#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_check(mut env: JNIEnv, _: JClass, form: JString) -> jstring {
    let form = text(&mut env, &form);
    java(&env, Some(bridge::check(&form).to_string()))
}

/// The choices of the new wallet form.
#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_options(env: JNIEnv, _: JClass) -> jstring {
    java(&env, Some(bridge::options().to_string()))
}

/// Sats of an amount in BTC, or -1.
#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_parseBtc(mut env: JNIEnv, _: JClass, amount: JString) -> jlong {
    let amount = text(&mut env, &amount);
    parse_btc_amount(&amount).and_then(|sat| jlong::try_from(sat).ok()).unwrap_or(-1)
}

#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_feeOk(mut env: JNIEnv, _: JClass, fee: JString) -> jboolean {
    let fee = text(&mut env, &fee);
    if bridge::parse_fee(&fee).is_ok() { JNI_TRUE } else { JNI_FALSE }
}

#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_formatBtc(env: JNIEnv, _: JClass, sat: jlong) -> jstring {
    java(&env, Some(format_btc(sat.max(0) as u64)))
}

#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_formatTime(env: JNIEnv, _: JClass, secs: jlong) -> jstring {
    java(&env, Some(format_unix_time(secs.max(0) as u64)))
}

#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_releaseText(env: JNIEnv, _: JClass, estimate: jlong) -> jstring {
    java(&env, Some(release_text(estimate.max(0) as u64, unix_now())))
}

/// QR code as rows of 0 and 1, one row per line. Null if the text is too long.
#[no_mangle]
pub extern "system" fn Java_io_github_valerio_1vaccaro_jadewallet_Native_qr(mut env: JNIEnv, _: JClass, content: JString) -> jstring {
    let content = text(&mut env, &content);
    java(&env, bridge::qr(&content))
}
