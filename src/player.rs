use crate::progress;
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, Interface, PCWSTR, w},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub enum Mode {
    Desktop,
    Login,
    Progress,
    Room(u64),
}

pub fn run(mode: Mode) -> super::Result<()> {
    session(mode).map_err(|e| format!("WebView2 · {e}"))
}

fn create_controller(hwnd: HWND) -> Result<ICoreWebView2Controller> {
    let profile = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("缺少 LOCALAPPDATA")?)
        .join("dst-drops/WebView2");
    std::fs::create_dir_all(&profile)?;
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &HSTRING::from(profile.as_os_str()),
                None,
                &handler,
            )
            .map_err(Error::WindowsError)
        }),
        Box::new(move |hr, env| {
            hr?;
            let _ = tx.send(env);
            Ok(())
        }),
    )?;
    let env = rx.recv()?.ok_or("未能初始化 WebView2 Runtime")?;
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            env.CreateCoreWebView2Controller(hwnd, &handler)
                .map_err(Error::WindowsError)
        }),
        Box::new(move |hr, ctrl| {
            hr?;
            let _ = tx.send(ctrl);
            Ok(())
        }),
    )?;
    rx.recv()?.ok_or_else(|| "创建 WebView2 控制器失败".into())
}

fn evaluate(web: &ICoreWebView2, script: &'static str) -> Result<serde_json::Value> {
    let web = web.clone();
    let (tx, rx) = mpsc::channel();
    ExecuteScriptCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            web.ExecuteScript(&HSTRING::from(script), &handler)
                .map_err(Error::WindowsError)
        }),
        Box::new(move |hr, value| {
            hr?;
            let _ = tx.send(value);
            Ok(())
        }),
    )?;
    Ok(serde_json::from_str(&rx.recv()?)?)
}

thread_local! {
    static CONTROLLER: std::cell::RefCell<Option<ICoreWebView2Controller>> = const { std::cell::RefCell::new(None) };
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if crate::tray::handle(hwnd, msg, lp) {
        return LRESULT(0);
    }
    unsafe {
        match msg {
            WM_SHOWWINDOW => {
                if let Some(ctrl) = CONTROLLER.with_borrow(Clone::clone) {
                    let _ = ctrl.SetIsVisible(wp.0 != 0);
                }
            }
            WM_DPICHANGED => {
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                return LRESULT(0);
            }
            WM_SIZE | WM_MOVE => {
                // COM 调用可能触发嵌套窗口消息，先释放线程局部借用。
                if let Some(ctrl) = CONTROLLER.with_borrow(Clone::clone) {
                    if msg == WM_MOVE {
                        let _ = ctrl.NotifyParentWindowPositionChanged();
                    } else {
                        let visible = wp.0 != SIZE_MINIMIZED as usize;
                        let mut size = RECT::default();
                        if visible && GetClientRect(hwnd, &mut size).is_ok() {
                            let _ = ctrl.SetBounds(size);
                        }
                        let _ = ctrl.SetIsVisible(visible);
                    }
                }
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

fn session(mode: Mode) -> Result<()> {
    // 所有 COM 调用及窗口消息都在同一 STA 线程执行。
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    };
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            hInstance: instance,
            // Win32 的 MAKEINTRESOURCEW(1)，对应 assets/app.rc 中的图标编号。
            hIcon: LoadIconW(Some(instance), PCWSTR(std::ptr::without_provenance(1)))?,
            lpszClassName: w!("DstDropsWindow"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpfnWndProc: Some(window_proc),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread().into());
        }
        let dpi = GetDpiForSystem() as i32;
        CreateWindowExW(
            WS_EX_APPWINDOW,
            class.lpszClassName,
            if matches!(mode, Mode::Desktop) {
                w!("DST Drops · 饥荒联机版直播掉落助手")
            } else {
                w!("DST Drops · B 站登录 · 登录后关闭此窗口")
            },
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (1100 * dpi / 96).min(GetSystemMetrics(SM_CXSCREEN) * 9 / 10),
            (760 * dpi / 96).min(GetSystemMetrics(SM_CYSCREEN) * 9 / 10),
            None,
            None,
            Some(class.hInstance),
            None,
        )?
    };
    let ctrl = create_controller(hwnd)?;
    if matches!(mode, Mode::Desktop) && !crate::tray::install(hwnd) {
        return Err("无法创建系统托盘图标".into());
    }
    let login = matches!(mode, Mode::Login | Mode::Desktop);
    let web = unsafe {
        let web = ctrl.CoreWebView2()?;
        web.cast::<ICoreWebView2_8>()?.SetIsMuted(true)?;
        ctrl.SetIsVisible(!matches!(mode, Mode::Progress))?;
        if login {
            CONTROLLER.set(Some(ctrl.clone()));
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        web
    };
    let result = if matches!(mode, Mode::Desktop) {
        crate::desktop::run(hwnd, &ctrl, &web)
    } else {
        drive(hwnd, &ctrl, &web, mode)
    };
    CONTROLLER.set(None);
    unsafe {
        ctrl.Close()?;
        if IsWindow(Some(hwnd)).as_bool() {
            DestroyWindow(hwnd)?;
        }
    }
    result
}

fn played_seconds(wall: f64, delta: f64) -> f64 {
    // 跳转、重新加载及长时间挂起不能补算为连续观看。
    if wall <= 5.0 && delta > 0.0 && delta <= wall + 0.5 {
        wall.min(delta)
    } else {
        0.0
    }
}

// 第二阶段的基础过滤始终保留。独立查询只用活动页的登录上下文。
fn filter_assets(web: &ICoreWebView2, progress_only: bool) -> Result<()> {
    unsafe {
        let env = web.cast::<ICoreWebView2_2>()?.Environment()?;
        let mut token = 0;
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let empty =
                        env.CreateWebResourceResponse(None, 204, w!("No Content"), w!(""))?;
                    args.SetResponse(&empty)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        for kind in [
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE,
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT,
        ] {
            web.AddWebResourceRequestedFilter(w!("https://*.hdslb.com/*"), kind)?;
        }
        if progress_only {
            for kind in [
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
            ] {
                web.AddWebResourceRequestedFilter(w!("https://*.hdslb.com/*"), kind)?;
            }
            return Ok(());
        }
        for script in [
            w!("https://activity.hdslb.com/blackboard/static/*/footer-v2.min.js*"),
            w!("https://activity.hdslb.com/blackboard/static/*/skin-v2.min.js*"),
            w!("https://s1.hdslb.com/bfs/seed/jinkela/short/pc-client/bili-fonts.js*"),
        ] {
            web.AddWebResourceRequestedFilter(script, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT)?;
        }
    }
    Ok(())
}

// 只按明确的界面组件名过滤。数字命名的分块也可能含有平台计时逻辑。
fn light_scripts(web: &ICoreWebView2, enable: bool) -> Result<()> {
    let patterns = [
        "https://*.hdslb.com/*/navbar-v3*.js*",
        "https://*.hdslb.com/*/level-charge*.js*",
        "https://*.hdslb.com/*/liveRoomActivityPendant*.js*",
    ];
    for pattern in patterns.into_iter().map(HSTRING::from) {
        unsafe {
            if enable {
                web.AddWebResourceRequestedFilter(
                    &pattern,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
                )?;
            } else {
                web.RemoveWebResourceRequestedFilter(
                    &pattern,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT,
                )?;
            }
        }
    }
    Ok(())
}

fn room_bounds(light: bool) -> RECT {
    let scale = if light { 20 } else { 30 };
    RECT {
        right: 16 * scale,
        bottom: 9 * scale,
        ..Default::default()
    }
}

fn drive(
    hwnd: HWND,
    ctrl: &ICoreWebView2Controller,
    web: &ICoreWebView2,
    mode: Mode,
) -> Result<()> {
    let url = match mode {
        Mode::Desktop => unreachable!(),
        Mode::Login => "https://passport.bilibili.com/login".to_owned(),
        Mode::Progress => progress::PAGE.to_owned(),
        Mode::Room(id) => format!("https://live.bilibili.com/{id}"),
    };
    let mut light = std::env::var_os("DST_DROPS_COMPAT").is_none();
    let mut rect = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut rect)?;
        if matches!(mode, Mode::Room(_)) {
            ctrl.SetBounds(room_bounds(light))?;
            filter_assets(web, false)?;
            if light {
                light_scripts(web, true)?;
            }
        } else {
            ctrl.SetBounds(rect)?;
            if matches!(mode, Mode::Progress) {
                filter_assets(web, true)?;
            }
        }
        web.Navigate(&HSTRING::from(url))?;
        if SetTimer(Some(hwnd), 1, 1000, None) == 0 {
            return Err("启动监测定时器失败".into());
        }
    }
    let (tx, stop) = mpsc::channel();
    let scheduled = std::env::var_os("DST_DROPS_SCHEDULED").is_some();
    let gui = std::env::var_os("DST_DROPS_GUI").is_some();
    if matches!(mode, Mode::Progress) {
        if !gui {
            println!("正在查询 B 站活动页…");
        }
    } else if matches!(mode, Mode::Login) && !scheduled {
        println!("请在 B 站页面登录，确认成功后关闭登录窗口。");
    } else {
        if !scheduled {
            println!("后台静音模式，按回车退出。每 5 分钟查询 B 站时长，房间资格需核实。");
        }
        std::thread::spawn(move || {
            let input = std::io::stdin().read_line(&mut String::new());
            if scheduled || matches!(input,Ok(n) if n>0) {
                let _ = tx.send(());
            }
        });
    }
    let mut since = Instant::now();
    let (ended_tx, ended_rx) = mpsc::channel();
    if scheduled && let Mode::Room(id) = mode {
        // 房间查询有网络延迟，不能占用 WebView2 的消息线程。
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(30));
                if matches!(
                    super::room_info(id).and_then(|v| super::offline(&v)),
                    Ok(true)
                ) {
                    let _ = ended_tx.send(());
                    break;
                }
            }
        });
    }
    let mut previous = None;
    let mut seconds = 0.0;
    let mut hidden = false;
    let mut keep_visible = false;
    let mut next_report = 60.0;
    let mut next_query = Instant::now();
    let mut query_until = next_query + Duration::from_secs(25);
    let mut msg = MSG::default();
    while unsafe { IsWindow(Some(hwnd)).as_bool() } {
        unsafe {
            let status = GetMessageW(&mut msg, None, 0, 0).0;
            if status < 0 {
                return Err("读取窗口消息失败".into());
            }
            if status == 0 || stop.try_recv().is_ok() {
                break;
            }
            if msg.hwnd != hwnd || msg.message != WM_TIMER || msg.wParam.0 != 1 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                continue;
            }
        }
        if (matches!(mode, Mode::Progress) || (!gui && matches!(mode, Mode::Room(_))))
            && Instant::now() >= next_query
        {
            let value = evaluate(web, include_str!("progress.js"));
            if gui
                && let Ok(v) = &value
                && !v.is_null()
            {
                progress::describe(v)?;
                println!(
                    "{}",
                    serde_json::json!({"binding":v["bind_status"].as_i64(),"seconds":v["duration"].as_u64()})
                );
                break;
            }
            let result = match value {
                Ok(v) if v.is_null() && Instant::now() < query_until => None,
                Ok(v) if !v.is_null() => Some(progress::describe(&v)),
                _ => Some(Err("无法读取 B 站观看时长，请检查网络或活动页面".into())),
            };
            if let Some(result) = result {
                if matches!(mode, Mode::Progress) {
                    println!("{}", result?);
                    break;
                }
                println!("\n{}", result.unwrap_or_else(|e| e));
                next_query = Instant::now() + Duration::from_secs(300);
                query_until = next_query + Duration::from_secs(25);
            }
        }
        match mode {
            Mode::Desktop => unreachable!(),
            Mode::Progress => (),
            Mode::Login => (),
            Mode::Room(id) => {
                if ended_rx.try_recv().is_ok() {
                    println!("房间 {id} 已下播，重新选房");
                    break;
                }
                let position = evaluate(web, include_str!("play.js"))?.as_f64();
                let now = Instant::now();
                if let (Some((old, at)), Some(pos)) = (previous, position) {
                    let wall = now.duration_since(at).as_secs_f64();
                    let elapsed = played_seconds(wall, pos - old);
                    if elapsed > 0.0 {
                        if seconds == 0.0 {
                            println!("检测到视频播放");
                        }
                        seconds += elapsed;
                        since = now;
                    }
                }
                previous = position.map(|p| (p, now));
                // 等播放器完成选档再停绘。部分直播页隐藏后会暂停，只恢复一次。
                let hide = !hidden && !keep_visible && seconds >= 15.0;
                let restore = hidden && since.elapsed().as_secs() >= 6;
                if hide || restore {
                    if light {
                        // WebView 停绘后同时跳过直播页的布局工作，恢复时还原。
                        let _ = evaluate(
                            web,
                            if hide {
                                "document.body.style.contentVisibility = 'hidden'"
                            } else {
                                "document.body.style.removeProperty('content-visibility')"
                            },
                        );
                    }
                    unsafe {
                        ctrl.SetIsVisible(restore)?;
                        if let Ok(view) = web.cast::<ICoreWebView2_19>() {
                            let _ = view.SetMemoryUsageTargetLevel(if hide {
                                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                            } else {
                                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                            });
                        }
                    }
                    hidden = hide;
                    keep_visible = restore;
                }
                // 网站更新可能让分块脚本成为必需依赖。每个房间最多退回一次。
                if light && since.elapsed().as_secs() >= 25 {
                    light_scripts(web, false)?;
                    unsafe {
                        ctrl.SetBounds(room_bounds(false))?;
                        ctrl.SetIsVisible(true)?;
                        web.Reload()?;
                    }
                    light = false;
                    hidden = false;
                    previous = None;
                    since = Instant::now();
                    if !gui {
                        println!("播放未推进，已恢复兼容模式");
                    }
                    continue;
                }
                if since.elapsed().as_secs() >= 60 {
                    return Err("连续 60 秒未检测到视频推进，请检查登录、网络或房间状态".into());
                }
                if gui {
                    println!(
                        "{}",
                        serde_json::json!({"room":id,"elapsed":seconds as u64,"stalled":since.elapsed().as_secs()>=6,"compat":!light})
                    );
                } else if scheduled && seconds >= next_report {
                    println!("\n本次本地播放约 {:.0} 秒", seconds);
                    next_report += 60.0;
                } else if !scheduled && seconds > 0.0 {
                    print!("\r本地累计播放约 {:.0} 秒  ", seconds);
                    std::io::Write::flush(&mut std::io::stdout())?;
                }
            }
        }
    }
    println!();
    Ok(())
}

#[test]
fn counts_only_continuous_playback() {
    assert_eq!(played_seconds(1.0, 0.8), 0.8);
    assert_eq!(played_seconds(1.0, 1.2), 1.0);
    for (wall, delta) in [(1.0, 0.0), (1.0, -1.0), (1.0, 30.0), (20.0, 20.0)] {
        assert_eq!(played_seconds(wall, delta), 0.0);
    }
}
