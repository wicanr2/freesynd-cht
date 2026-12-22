// SPDX-License-Identifier: GPL-3.0-or-later
//! Android 進入點與 JNI 橋接。
//!
//! 本模組有四類 unsafe，都在 JNI 或 C 邊界，無法以安全 API 取代，故整個模組 `allow(unsafe_code)`：
//! `#[unsafe(no_mangle)]` 匯出符號給 android-activity 與 Java、`__android_log_write` 的 FFI 宣告與呼叫、
//! `JavaVM::from_raw`、把 GameActivity 的全域參照包成 `JObject`（`Env::as_cast_raw`）。
//!
//! # 啟動步驟
//!
//! 對照桌面 `apps/freesynd/src/main.rs`：
//!
//! 1. 日誌：logcat（Info 以上）加上 `<根目錄>/game.log`。
//! 2. 路徑（設計文件 8.2 節）：根目錄是 `AndroidApp::internal_data_path()`。Java 端在載入本程式庫前已把 APK 內的
//!    FreeSynd 資料（`fonts/`、`lang/`、`ref/`、`cursors/`）複製到根目錄，原版資料由匯入畫面放在 `synd-data/`。
//! 3. 讀 `user.conf`、驗原版資料（`test_data`）。失敗時請 Java 端回匯入畫面，程式結束。
//! 4. 觸控設定：快照來源 [`crate::snapshot::menu_snapshot`]，平台服務經 JNI 交給 `MainActivity`，`touch.toml` 有就讀。
//! 5. `EventLoop::builder().with_android_app(app)`，交給 [`fs_platform::run_android`]。
//!
//! winit 一個行程只能建一次事件迴圈，迴圈結束後直接結束行程。
//!
//! # JNI 介面
//!
//! Rust 呼叫 Java（`MainActivity` 的實例方法，在遊戲迴圈執行緒上呼叫；Java 端自行切到 UI 執行緒）：
//!
//! | 方法 | 簽章 | 時機 |
//! |---|---|---|
//! | `promptText(int requestId, String title, String initial, int maxChars)` | `(ILjava/lang/String;Ljava/lang/String;I)V` | `PlatformRequest::PromptText` |
//! | `haptic(int kind)` | `(I)V` | `PlatformRequest::Haptic`，0 長按、1 切換 |
//! | `toast(int dropped)` | `(I)V` | `PlatformRequest::Toast` |
//! | `reimportData()` | `()V` | 設定或原版資料驗證失敗，原因只寫進日誌 |
//! | `String localeTags()` | `()Ljava/lang/String;` | 啟動時取 App 的語言（BCP 47，逗號分隔），決定 `language = 0` 時的遊戲語言 |
//!
//! Java 呼叫 Rust（`MainActivity` 的 native 方法，在 UI 執行緒上呼叫，只放進佇列，由遊戲迴圈每幀取出）：
//!
//! | 方法 | 對應 |
//! |---|---|
//! | `nativeOnTextPromptResult(int requestId, String text)` | `HostEvent::TextResult`，取消時 `text` 為 null |
//! | `nativeOnInsets(int left, int top, int right, int bottom)` | `HostEvent::Insets`，實體像素 |
//! | `nativeOnBackPressed()` | `HostEvent::Back` |
//! | `nativeOnDestroy()` | 設 [`DESTROYED`]，執行器在下一輪結束事件迴圈（winit 不轉發 `MainEvent::Destroy`），行程隨後結束 |

#![allow(unsafe_code)]

use std::ffi::{CString, c_char, c_int};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use fs_engine::common::{Lang, set_display_profile};
use fs_game::{GameState, new_app};
use fs_platform::{HostEvent, RunConfig, TouchHost, TouchSetup, parse_touch_settings};
use fs_touch::{HapticKind, Insets, PlatformRequest};
use fs_utils::io::file::FilePaths;
use jni::errors::LogErrorAndDefault;
use jni::objects::{JObject, JString};
use jni::sys::{jint, jobject};
use jni::{Env, EnvUnowned, JValue, JavaVM, jni_sig, jni_str};
use winit::event_loop::EventLoop;
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::platform::android::activity::AndroidApp;

/// Java 端交回、還沒被遊戲迴圈取走的事件。
///
/// JNI 的 native 方法沒有使用者資料指標可以帶狀態，只能用全域佇列；這是本專案「不用全域可變狀態」的例外，
/// 只在 JNI 邊界使用，遊戲迴圈每幀以 [`AndroidHost::poll`] 整批取走。
static HOST_QUEUE: Mutex<Vec<HostEvent>> = Mutex::new(Vec::new());

/// `MainActivity.onDestroy` 已呼叫。winit 一個行程只能建一次事件迴圈，Activity 銷毀後無法接續新的 Activity，
/// 所以結束行程；下次啟動是新行程（切背景時已寫過自動存檔）。
static DESTROYED: AtomicBool = AtomicBool::new(false);

fn push_host_event(e: HostEvent) {
    match HOST_QUEUE.lock() {
        Ok(mut q) => q.push(e),
        Err(p) => p.into_inner().push(e),
    }
}

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

unsafe extern "C" {
    /// bionic 的 `_exit`：直接結束行程，不跑 atexit 與 C++ 靜態解構子。
    fn _exit(status: c_int) -> !;
}

/// 結束行程。不用 `std::process::exit`：libc 的 `exit` 在呼叫的執行緒上跑 C++ 靜態解構子，其中 android-activity
/// 內含的 GameTextInput 以建構時保存的主執行緒 JNIEnv 呼叫 `DeleteGlobalRef`，CheckJNI 會中止行程。Activity
/// 銷毀時主執行緒卡在 `android_app_free` 等本執行緒，還沒輪到 `GameTextInput_destroy`，所以這個靜態物件一定還在。
/// game.log 每筆都已 flush，沒有要靠 `exit` 沖出的緩衝。
fn exit_process(code: i32) -> ! {
    log::logger().flush();
    // SAFETY：`_exit` 不回傳，也不碰任何 Rust 狀態。
    unsafe { _exit(code) }
}

/// 轉送到 logcat 的記錄器，標籤 `freesynd`。
struct Logcat;

impl log::Log for Logcat {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }

    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        // android/log.h 的 ANDROID_LOG_INFO 等
        let prio = match r.level() {
            log::Level::Error => 6,
            log::Level::Warn => 5,
            log::Level::Info => 4,
            log::Level::Debug => 3,
            log::Level::Trace => 2,
        };
        let text = format!("[{}] {}", r.target(), r.args()).replace('\0', "\\0");
        let Ok(text) = CString::new(text) else { return };
        // SAFETY：兩個指標都指向以 NUL 結尾、在呼叫期間有效的字串。
        unsafe {
            __android_log_write(prio, c"freesynd".as_ptr(), text.as_ptr());
        }
    }

    fn flush(&self) {}
}

fn init_logging(root: &Path, mask: &str) {
    let path = root.join("game.log");
    if let Err(e) = fs_utils::log::initialize_with_chain(mask, &path, Some(Box::new(Logcat))) {
        // game.log 開不了：只寫 logcat
        static FALLBACK: Logcat = Logcat;
        let _ = log::set_logger(&FALLBACK);
        log::set_max_level(log::LevelFilter::Info);
        log::warn!(target: "Main", "Cannot open {}: {e}", path.display());
    }
}

/// 在遊戲迴圈執行緒上呼叫 `MainActivity` 的實例方法。
fn call_activity(
    app: &AndroidApp,
    f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<()>,
) -> jni::errors::Result<()> {
    let vm = JavaVM::singleton()?;
    let raw = app.activity_as_ptr() as jobject;
    vm.attach_current_thread(|env| {
        // SAFETY：`raw` 是 GameActivity glue 持有的全域參照，在 Activity 存活期間有效；
        // `as_cast_raw` 不取得所有權，也會檢查型別。
        let act = unsafe { env.as_cast_raw::<JObject>(&raw)? };
        let r = f(env, &act);
        if r.is_err() && env.exception_check() {
            env.exception_describe();
            env.exception_clear();
        }
        r
    })
}

/// 經 JNI 代辦觸控層請求的 [`TouchHost`]。
struct AndroidHost {
    app: AndroidApp,
}

impl TouchHost for AndroidHost {
    fn request(&mut self, req: &PlatformRequest) {
        let r = match req {
            PlatformRequest::PromptText { request_id, title, initial, max_bytes } => {
                call_activity(&self.app, |env, act| {
                    let t = JString::new(env, title)?;
                    let i = JString::new(env, initial)?;
                    env.call_method(
                        act,
                        jni_str!("promptText"),
                        jni_sig!("(ILjava/lang/String;Ljava/lang/String;I)V"),
                        &[
                            JValue::Int(*request_id as jint),
                            JValue::Object(&t),
                            JValue::Object(&i),
                            JValue::Int(*max_bytes as jint),
                        ],
                    )?;
                    Ok(())
                })
            }
            PlatformRequest::Haptic(kind) => {
                let k = match kind {
                    HapticKind::LongPress => 0,
                    HapticKind::Toggle => 1,
                };
                call_activity(&self.app, |env, act| {
                    env.call_method(act, jni_str!("haptic"), jni_sig!("(I)V"), &[JValue::Int(k)])?;
                    Ok(())
                })
            }
            PlatformRequest::Toast { dropped } => call_activity(&self.app, |env, act| {
                env.call_method(act, jni_str!("toast"), jni_sig!("(I)V"), &[JValue::Int(*dropped as jint)])?;
                Ok(())
            }),
        };
        if let Err(e) = r {
            log::error!(target: "Android", "JNI 呼叫失敗（{req:?}）：{e}");
        }
    }

    fn poll(&mut self, out: &mut Vec<HostEvent>) {
        match HOST_QUEUE.lock() {
            Ok(mut q) => out.append(&mut q),
            Err(p) => out.append(&mut p.into_inner()),
        }
    }

    fn init_failed(&mut self, msg: &str) {
        reimport(&self.app, msg);
    }

    fn destroyed(&self) -> bool {
        DESTROYED.load(Ordering::Acquire)
    }
}

/// `language = 0` 時的遊戲語言。先看 App 的語言：Android 13 起可在系統設定替單一 App 指定語言，
/// 這只反映在 Activity 的 Configuration，系統語言屬性（`sys_locale` 讀的 `persist.sys.locale`）不變。
/// 取不到時退回系統語言。
fn app_language(app: &AndroidApp) -> Lang {
    let mut tags = String::new();
    let r = call_activity(app, |env, act| {
        let obj = env.call_method(act, jni_str!("localeTags"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        let s = env.cast_local::<JString>(obj)?;
        if !s.is_null() {
            tags = s.try_to_string(env)?;
        }
        Ok(())
    });
    if let Err(e) = r {
        log::warn!(target: "Android", "localeTags 呼叫失敗，改用系統語言：{e}");
        return fs_platform::system_language();
    }
    log::info!(target: "Android", "App 語言：{tags}");
    if tags.is_empty() {
        return fs_platform::system_language();
    }
    fs_platform::language_from_locales(tags.split(',').map(str::to_owned))
}

/// 請 Java 端回到匯入畫面（清除已驗證標記），等它啟動新的 Activity 後結束行程。
fn reimport(app: &AndroidApp, reason: &str) {
    log::error!(target: "Android", "回到匯入畫面：{reason}");
    let r = call_activity(app, |env, act| {
        env.call_method(act, jni_str!("reimportData"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    if let Err(e) = r {
        log::error!(target: "Android", "reimportData 呼叫失敗：{e}");
    }
    std::thread::sleep(Duration::from_millis(500));
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let root = app.internal_data_path().unwrap_or_else(|| PathBuf::from("."));
    // SAFETY：android-activity 給的 JavaVM 指標在行程存活期間有效。
    let _vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };

    let mut game = GameState::new();
    // 切到背景、進入任務檢討與世界地圖時寫 auto.fsg（設計文件 8.3 節）
    game.set_auto_save(true);
    let mut game_app = new_app(game);
    init_logging(&root, game_app.cli.log_mask());
    log::info!(target: "Main", "FreeSynd Android，資料根目錄 {}", root.display());

    let lang = app_language(&app);
    let paths = FilePaths::for_android(&root);
    let root_s = root.to_string_lossy().into_owned();
    if let Err(e) = game_app.read_configuration_with_paths(paths, &root_s, lang) {
        reimport(&app, &e.0);
        exit_process(1);
    }
    let profile = game_app.context.display_profile();
    set_display_profile(profile);

    let mut cfg = RunConfig::new("極道梟雄", profile);
    cfg.fullscreen = true;
    cfg.scale_factor = game_app.context.scale_factor();

    let source = Box::new(|a: &fs_engine::base_app::BaseApp<GameState>, ctx: &fs_platform::SnapshotCtx| {
        crate::snapshot::menu_snapshot(a, ctx)
    });
    let host = Box::new(AndroidHost { app: app.clone() });
    let mut touch = TouchSetup::new(source, host, &root, game_app.context.curr_language());
    if let Ok(text) = std::fs::read_to_string(root.join("touch.toml")) {
        touch.settings = parse_touch_settings(&text);
    }

    let event_loop = match EventLoop::builder().with_android_app(app.clone()).build() {
        Ok(el) => el,
        Err(e) => {
            log::error!(target: "Main", "無法建立事件迴圈：{e}");
            exit_process(1);
        }
    };
    let code = match fs_platform::run_android(event_loop, game_app, cfg, touch) {
        Ok(()) => 0,
        Err(e) => {
            log::error!(target: "Main", "{e}");
            1
        }
    };
    log::info!(target: "Main", "遊戲結束（{code}）");
    // 回到桌面：結束 Activity，再結束行程（winit 不允許第二個事件迴圈）
    let _ = call_activity(&app, |env, act| {
        env.call_method(act, jni_str!("finishAndRemoveTask"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    exit_process(code);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_wicanr2_freesyndcht_MainActivity_nativeOnTextPromptResult<'caller>(
    mut env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    request_id: jint,
    text: JString<'caller>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let text = if text.is_null() { None } else { Some(text.try_to_string(env)?) };
        push_host_event(HostEvent::TextResult { request_id: request_id as u32, text });
        Ok(())
    })
    .resolve::<LogErrorAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_wicanr2_freesyndcht_MainActivity_nativeOnInsets<'caller>(
    _env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
) {
    let px = |v: jint| v.max(0) as u32;
    push_host_event(HostEvent::Insets(Insets { left: px(left), top: px(top), right: px(right), bottom: px(bottom) }));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_wicanr2_freesyndcht_MainActivity_nativeOnBackPressed<'caller>(
    _env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
) {
    push_host_event(HostEvent::Back);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_wicanr2_freesyndcht_MainActivity_nativeOnDestroy<'caller>(
    _env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
) {
    DESTROYED.store(true, Ordering::Release);
}
