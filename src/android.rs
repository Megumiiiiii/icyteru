//! Android bridge: `android_main` entry point, JNI helpers for notifications,
//! file picking, clipboard, URL opening, and callbacks from `IcyteruNativeActivity`.

use std::{
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use jni::{
    JavaVM,
    objects::{GlobalRef, JObject, JObjectArray, JString, JValue},
    sys::{jboolean, jfloat},
};

use crate::{client::Command, ui::AppWindow};

static VM: OnceLock<JavaVM> = OnceLock::new();
static ACTIVITY: OnceLock<GlobalRef> = OnceLock::new();
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
static FOREGROUND: AtomicBool = AtomicBool::new(true);
static COMMANDS: OnceLock<tokio::sync::mpsc::UnboundedSender<Command>> = OnceLock::new();
static WINDOW: std::sync::Mutex<Option<slint::Weak<AppWindow>>> = std::sync::Mutex::new(None);
static PENDING_VISIT: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);
static INSETS: std::sync::Mutex<(f32, f32)> = std::sync::Mutex::new((0.0, 0.0));

const LOG_INFO: i32 = 4;
const LOG_ERROR: i32 = 6;

unsafe extern "C" {
    fn __android_log_write(prio: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
}

pub fn log_info(msg: &str) {
    if let Ok(cmsg) = std::ffi::CString::new(msg.replace('\0', " ")) {
        unsafe { __android_log_write(LOG_INFO, c"IcyteruNative".as_ptr(), cmsg.as_ptr()) };
    }
}

pub fn log_error(msg: &str) {
    if let Ok(cmsg) = std::ffi::CString::new(msg.replace('\0', " ")) {
        unsafe { __android_log_write(LOG_ERROR, c"IcyteruNative".as_ptr(), cmsg.as_ptr()) };
    }
}

/// Prebuilt `skia-bindings 0.157.0` references libc++'s `__hash_memory` (added in
/// LLVM 20 / NDK r29). Exporting it here satisfies the dynamic linker on NDK r27/r28.
#[unsafe(export_name = "_ZNSt6__ndk113__hash_memoryEPKvm")]
pub unsafe extern "C" fn cxx_hash_memory(data: *const u8, len: usize) -> usize {
    let bytes =
        if data.is_null() || len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(data, len) } };
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h as usize
}

/// Entry point loaded by `IcyteruNativeActivity` (`android.app.NativeActivity`).
#[unsafe(no_mangle)]
pub fn android_main(app: slint::android::AndroidApp) {
    std::panic::set_hook(Box::new(|info| {
        log_error(&format!("PANIC: {info}"));
    }));
    log_info("android_main entered");
    if let Some(dir) = app.internal_data_path() {
        // The usual temporary folder belongs to the shell; ours is beside the data.
        if let Some(own) = dir.parent() {
            // SAFETY: nothing else runs yet that could read the environment.
            unsafe { std::env::set_var("TMPDIR", own.join("cache")) };
        }
        let _ = DATA_DIR.set(dir);
    }
    unsafe {
        if let Ok(vm) = JavaVM::from_raw(app.vm_as_ptr().cast()) {
            let activity = std::mem::ManuallyDrop::new(JObject::from_raw(app.activity_as_ptr().cast()));
            if let Ok(env) = vm.attach_current_thread()
                && let Ok(global) = env.new_global_ref(&*activity)
            {
                let _ = ACTIVITY.set(global);
            }
            let _ = VM.set(vm);
        }
    }
    log_info("calling slint::android::init");
    let started = slint::android::init_with_event_listener(app, |event| {
        use slint::{
            ComponentHandle,
            android::android_activity::{MainEvent, PollEvent},
        };
        // Both follow the loss of all text layouts: another app was in front, or memory ran low.
        if let PollEvent::Main(MainEvent::InitWindow { .. } | MainEvent::LowMemory) = event {
            let window = WINDOW.lock().ok().and_then(|slot| slot.as_ref()?.upgrade());
            if let Some(window) = window {
                crate::platform::measure_again(window.window());
            }
        }
    });
    if let Err(error) = started {
        log_error(&format!("failed to initialize Slint Android backend: {error}"));
        return;
    }
    log_info("calling app::run_android");
    if let Err(error) = crate::app::run_android() {
        log_error(&format!("fatal error: {error}"));
        crate::report::note("start", &error);
    }
    log_info("app::run_android exited");
}

pub fn data_dir() -> Option<PathBuf> {
    DATA_DIR.get().cloned()
}

pub fn is_foreground() -> bool {
    FOREGROUND.load(Ordering::Relaxed)
}

pub fn bind_window(weak: slint::Weak<AppWindow>, commands: tokio::sync::mpsc::UnboundedSender<Command>) {
    if let Ok(mut slot) = WINDOW.lock() {
        *slot = Some(weak.clone());
    }
    // Asking to leave the app: only once nothing else can be closed.
    if let Some(weak) = WINDOW.lock().ok().and_then(|slot| slot.clone()) {
        let _ = weak.upgrade_in_event_loop(|window| {
            window.on_exit_app(finish_activity);
        });
    }
    if let Ok(insets) = INSETS.lock() {
        let (top, bottom) = *insets;
        if top > 0.0 || bottom > 0.0 {
            let _ = weak.upgrade_in_event_loop(move |window| {
                window.set_safe_top(top);
                window.set_safe_bottom(bottom);
            });
        }
    }
    let _ = COMMANDS.set(commands.clone());
    if let Ok(mut pending) = PENDING_VISIT.lock()
        && let Some((session, profile)) = pending.take()
    {
        let _ = commands.send(Command::Visit { session, profile });
    }
}

fn with_activity<R>(
    f: impl FnOnce(&mut jni::JNIEnv<'_>, &JObject<'_>) -> Result<R, String>,
) -> Result<R, String> {
    let vm = VM.get().ok_or("Android VM not initialized")?;
    let activity = ACTIVITY.get().ok_or("Android activity not initialized")?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    f(&mut env, activity.as_obj())
}

/// Call a method of the activity that takes and gives only text.
fn ask(method: &str, given: &[&str]) -> Result<String, String> {
    with_activity(|env, activity| {
        let mut texts = Vec::with_capacity(given.len());
        for text in given {
            texts.push(env.new_string(text).map_err(|e| e.to_string())?);
        }
        let values: Vec<JValue> = texts.iter().map(|text| JValue::Object(text)).collect();
        let signature = format!("({})Ljava/lang/String;", "Ljava/lang/String;".repeat(given.len()));
        let answer = env.call_method(activity, method, signature, &values).and_then(|answer| answer.l());
        if answer.is_err() {
            let _ = env.exception_clear();
        }
        let answer = JString::from(answer.map_err(|e| e.to_string())?);
        let answer: String = env.get_string(&answer).map_err(|e| e.to_string())?.into();
        Ok(answer)
    })
}

/// For methods that answer with what went wrong.
fn tell(method: &str, given: &[&str]) -> Result<(), String> {
    let trouble = ask(method, given)?;
    if trouble.is_empty() { Ok(()) } else { Err(trouble) }
}

/// Move a file of ours to the Downloads of the phone.
pub fn publish(path: &Path) -> Result<(), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    tell("publish", &[&path.to_string_lossy(), &name])
}

/// Hand a file in our cache to another app.
pub fn open_file(path: &Path, mime: &str) -> Result<(), String> {
    tell("openFile", &[&path.to_string_lossy(), mime])
}

pub fn seal(text: &str) -> Result<String, String> {
    let sealed = ask("seal", &[text])?;
    if sealed.is_empty() { Err("The keystore of this phone refused it.".into()) } else { Ok(sealed) }
}

pub fn unseal(sealed: &str) -> Option<String> {
    ask("unseal", &[sealed]).ok().filter(|text| !text.is_empty())
}

/// Starts a second process that only runs an interactive artifact (android/host.c).
pub fn host() -> Result<std::process::Command, String> {
    let folder = PathBuf::from(ask("libraryDir", &[])?);
    let mut process = std::process::Command::new(folder.join("libicyteru_host.so"));
    process.arg(folder.join("libicyteru_native.so")).env("LD_LIBRARY_PATH", &folder);
    Ok(process)
}

/// Pick a picture; it comes back to `AppWindow.picture-picked` with the same purpose.
pub fn pick_image(purpose: &str) {
    let _ = with_activity(|env, activity| {
        let purpose = env.new_string(purpose).map_err(|e| e.to_string())?;
        env.call_method(activity, "pickImage", "(Ljava/lang/String;)V", &[JValue::Object(&purpose)])
            .map_err(|e| e.to_string())?;
        Ok(())
    });
}

pub fn show_notification(
    title: &str,
    body: &str,
    session: &str,
    profile: &str,
    tag: &str,
) -> Result<(), String> {
    with_activity(|env, activity| {
        let j_title = env.new_string(title).map_err(|e| e.to_string())?;
        let j_body = env.new_string(body).map_err(|e| e.to_string())?;
        let j_session = env.new_string(session).map_err(|e| e.to_string())?;
        let j_profile = env.new_string(profile).map_err(|e| e.to_string())?;
        let j_tag = env.new_string(tag).map_err(|e| e.to_string())?;
        env.call_method(
            activity,
            "showNotification",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[
                JValue::Object(&j_title),
                JValue::Object(&j_body),
                JValue::Object(&j_session),
                JValue::Object(&j_profile),
                JValue::Object(&j_tag),
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn open_url(url: &str) -> Result<(), String> {
    with_activity(|env, activity| {
        let j_url = env.new_string(url).map_err(|e| e.to_string())?;
        env.call_method(activity, "openUrl", "(Ljava/lang/String;)V", &[JValue::Object(&j_url)])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn copy_text(text: &str) -> Result<(), String> {
    with_activity(|env, activity| {
        let j_text = env.new_string(text).map_err(|e| e.to_string())?;
        env.call_method(activity, "copyText", "(Ljava/lang/String;)V", &[JValue::Object(&j_text)])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn paste_text() -> Option<String> {
    with_activity(|env, activity| {
        let obj = env
            .call_method(activity, "pasteText", "()Ljava/lang/String;", &[])
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;
        if obj.is_null() {
            return Ok(None);
        }
        let jstr = JString::from(obj);
        let text: String = env.get_string(&jstr).map_err(|e| e.to_string())?.into();
        Ok(Some(text))
    })
    .ok()
    .flatten()
}

pub fn pick_files() {
    let _ = with_activity(|env, activity| {
        env.call_method(activity, "pickFiles", "()V", &[]).map_err(|e| e.to_string())?;
        Ok(())
    });
}

fn finish_activity() {
    let _ = with_activity(|env, activity| {
        env.call_method(activity, "finish", "()V", &[]).map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// The phone's back button or gesture: the window closes one layer, or leaves the app.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_megumii_icyteru_nativeapp_IcyteruNativeActivity_nativeBack(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
) {
    let weak = WINDOW.lock().ok().and_then(|slot| slot.clone());
    let Some(weak) = weak else {
        finish_activity();
        return;
    };
    if weak
        .upgrade_in_event_loop(|window| {
            window.set_back_presses(window.get_back_presses().wrapping_add(1));
        })
        .is_err()
    {
        finish_activity();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_megumii_icyteru_nativeapp_IcyteruNativeActivity_nativeOnForegroundChanged(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    foreground: jboolean,
) {
    // packaging/smoke-android.sh waits for this line.
    log_info(&format!("foreground: {}", foreground != 0));
    FOREGROUND.store(foreground != 0, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_megumii_icyteru_nativeapp_IcyteruNativeActivity_nativeOnInsetsChanged(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    top_dp: jfloat,
    bottom_dp: jfloat,
) {
    let top = top_dp.max(0.0);
    let bottom = bottom_dp.max(0.0);
    if let Ok(mut slot) = INSETS.lock() {
        *slot = (top, bottom);
    }
    let weak = WINDOW.lock().ok().and_then(|slot| slot.clone());
    if let Some(weak) = weak {
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.set_safe_top(top);
            window.set_safe_bottom(bottom);
        });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_megumii_icyteru_nativeapp_IcyteruNativeActivity_nativeOnNotificationOpen(
    mut env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    session: JString<'_>,
    profile: JString<'_>,
) {
    let session: String = env.get_string(&session).map(Into::into).unwrap_or_default();
    let profile: String = env.get_string(&profile).map(Into::into).unwrap_or_default();
    if session.is_empty() {
        return;
    }
    if let Some(commands) = COMMANDS.get() {
        let _ = commands.send(Command::Visit { session, profile });
    } else if let Ok(mut pending) = PENDING_VISIT.lock() {
        *pending = Some((session, profile));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_megumii_icyteru_nativeapp_IcyteruNativeActivity_nativeOnFilesPicked(
    mut env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    paths: JObjectArray<'_>,
) {
    let Ok(len) = env.get_array_length(&paths) else { return };
    let mut picked = Vec::with_capacity(len as usize);
    for i in 0..len {
        let Ok(elem) = env.get_object_array_element(&paths, i) else { continue };
        let jstr = JString::from(elem);
        if let Ok(path) = env.get_string(&jstr) {
            picked.push(PathBuf::from(String::from(path)));
        }
    }
    if picked.is_empty() {
        return;
    }
    let weak = WINDOW.lock().ok().and_then(|slot| slot.clone());
    if let Some(weak) = weak {
        let _ = weak.upgrade_in_event_loop(move |window| {
            crate::composer::add_paths(&window, picked);
        });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_megumii_icyteru_nativeapp_IcyteruNativeActivity_nativeOnImagePicked(
    mut env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    purpose: JString<'_>,
    path: JString<'_>,
) {
    let purpose: String = env.get_string(&purpose).map(Into::into).unwrap_or_default();
    let path: String = env.get_string(&path).map(Into::into).unwrap_or_default();
    let weak = WINDOW.lock().ok().and_then(|slot| slot.clone());
    if let Some(weak) = weak {
        let _ = weak.upgrade_in_event_loop(move |window| {
            window.invoke_picture_picked(purpose.into(), path.into());
        });
    }
}
