use std::sync::OnceLock;
use windows::{
    Win32::{
        Foundation::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CALLBACK: u32 = WM_APP + 1;
const OPEN: usize = 1;
const EXIT: usize = 2;
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

fn notify(hwnd: HWND, op: NOTIFY_ICON_MESSAGE) -> bool {
    let mut icon = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: CALLBACK,
        hIcon: HICON(unsafe { GetClassLongPtrW(hwnd, GCLP_HICON) } as *mut _),
        ..Default::default()
    };
    let tip = w!("DST Drops · 双击打开，右键退出");
    unsafe {
        icon.szTip[..tip.len()].copy_from_slice(tip.as_wide());
        Shell_NotifyIconW(op, &icon).as_bool()
    }
}

pub fn install(hwnd: HWND) -> bool {
    TASKBAR_CREATED.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    notify(hwnd, NIM_ADD)
}

fn restore(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(
            hwnd,
            if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        let _ = SetForegroundWindow(hwnd);
    }
}

fn menu(hwnd: HWND) -> windows::core::Result<()> {
    unsafe {
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor)?;
        let menu = CreatePopupMenu()?;
        let choice = (|| -> windows::core::Result<i32> {
            AppendMenuW(menu, MF_STRING, OPEN, w!("打开 DST Drops"))?;
            AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
            AppendMenuW(menu, MF_STRING, EXIT, w!("退出程序"))?;
            let _ = SetForegroundWindow(hwnd);
            Ok(TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                cursor.x,
                cursor.y,
                None,
                hwnd,
                None,
            )
            .0)
        })();
        DestroyMenu(menu)?;
        // 让 Windows 在用户点到菜单外时正确收起托盘菜单。
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        match choice? as usize {
            OPEN => restore(hwnd),
            EXIT => DestroyWindow(hwnd)?,
            _ => {}
        }
        Ok(())
    }
}

pub fn handle(hwnd: HWND, msg: u32, lp: LPARAM) -> bool {
    let Some(&created) = TASKBAR_CREATED.get() else {
        return false;
    };
    match msg {
        WM_CLOSE => {
            // 不让托盘不可用时的窗口永久隐藏。
            if notify(hwnd, NIM_MODIFY) || notify(hwnd, NIM_ADD) {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            } else {
                restore(hwnd);
                unsafe {
                    MessageBoxW(
                        Some(hwnd),
                        w!("系统托盘不可用，窗口将保留。"),
                        w!("DST Drops"),
                        MB_ICONWARNING,
                    );
                }
            }
        }
        CALLBACK => match lp.0 as u32 {
            WM_LBUTTONDBLCLK => restore(hwnd),
            WM_RBUTTONUP => menu(hwnd).unwrap_or_else(|_| restore(hwnd)),
            _ => {}
        },
        WM_DESTROY => {
            notify(hwnd, NIM_DELETE);
            unsafe {
                PostQuitMessage(0);
            }
        }
        _ if created != 0 && msg == created => {
            if !notify(hwnd, NIM_ADD) && !notify(hwnd, NIM_MODIFY) {
                restore(hwnd);
            }
        }
        _ => return false,
    }
    true
}
