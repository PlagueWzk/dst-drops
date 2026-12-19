use serde_json::{Value, json};
use windows::{
    Win32::{
        Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{HSTRING, PCWSTR, Result, w},
};

const ACTION: u32 = WM_APP + 2;
const BUTTONS: [(&str, &str); 13] = [
    ("login", "扫码登录"),
    ("refresh", "刷新"),
    ("binding", "绑定科雷"),
    ("rules", "活动规则"),
    ("details", "科雷详情"),
    ("steam", "Steam"),
    ("community", "其乐"),
    ("list", "活动推荐"),
    ("check", "检测房间"),
    ("select", "切换房间"),
    ("start", "开始挂机"),
    ("stop", "停止挂机"),
    ("reward", "奖励图片"),
];

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if crate::tray::handle(hwnd, msg, lp) {
        return LRESULT(0);
    }
    unsafe {
        if msg == WM_COMMAND {
            let id = wp.0 & 0xffff;
            if (1..=BUTTONS.len()).contains(&id) && wp.0 >> 16 == 0
                || id == 100 && wp.0 >> 16 == CBN_SELCHANGE as usize
            {
                let _ = PostMessageW(Some(hwnd), ACTION, WPARAM(id), LPARAM(0));
            }
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

fn summary(v: &Value) -> String {
    let text = |key: &str| v[key].as_str().unwrap_or("");
    let mut lines = vec![format!(
        "{}   {}",
        v["campaign"]["name"].as_str().unwrap_or("科雷活动"),
        text("status")
    )];
    if let Some(e) = v["campaignError"].as_str() {
        lines.push(e.into())
    }
    let a = &v["account"];
    lines.push(if v["login"] == true {
        "请用哔哩哔哩 App 扫码并确认登录".into()
    } else if v["signed"] != true {
        "尚未登录 · 请扫码登录后开始挂机".into()
    } else if a.is_null() {
        if v["accountBusy"] == true {
            "正在查询账号进度…"
        } else {
            "账号查询失败，请刷新"
        }
        .into()
    } else {
        crate::progress::describe(
            &json!({"code":0,"bind_status":a["binding"],"duration":a["seconds"]}),
        )
        .unwrap_or_else(|e| e)
    });
    if v["enabled"] == false {
        lines.push("挂机已停止".into())
    } else if let Some(room) = v["player"]["room"].as_u64() {
        lines.push(format!(
            "房间 {room}   ·   本地已接收 {} 秒   ·   最低可用画质",
            v["player"]["elapsed"]
        ));
    } else if v["running"] == true {
        lines.push("正在选房并连接直播流…".into())
    } else if v["retry"].as_i64().unwrap_or(0) > crate::campaign::now() {
        lines.push("等待重试…".into())
    } else {
        lines.push("已开启挂机 · 等待活动有效及账号绑定确认".into())
    }
    if v["usingRecommendations"] == true {
        lines.push("已改用活动推荐房间".into())
    }
    if let Some(room) = v["noProgressRoom"].as_u64() {
        lines.push(format!("房间 {room} 的平台时长未增长，已重新选房"))
    }
    if v["checking"] == true {
        lines.push("正在检测房间…".into())
    }
    if v["listing"] == true {
        lines.push("正在加载活动推荐，请展开房间列表…".into())
    }
    if v["steamError"] == true || v["communityError"] == true {
        lines.push("部分预告查询失败，保留上次结果".into())
    }
    for k in ["error", "report", "listError", "news"] {
        if !text(k).is_empty() {
            lines.push(text(k).to_owned())
        }
    }
    lines.join("\n").replace('\n', "\r\n")
}

pub fn run(mut update: impl FnMut(&str, &str) -> Value) -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), PCWSTR(std::ptr::without_provenance(1)))?,
            lpszClassName: w!("DstDropsWindow"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpfnWndProc: Some(window_proc),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class.lpszClassName,
            w!("DST Drops · 饥荒联机版直播掉落助手"),
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            746,
            570,
            None,
            None,
            Some(instance),
            None,
        )?;
        let font = CreateFontW(
            -16,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            DEFAULT_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        );
        let control = |kind: PCWSTR,
                       label: &str,
                       id: usize,
                       x,
                       y,
                       width,
                       height,
                       style: WINDOW_STYLE|
         -> Result<HWND> {
            let c = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                kind,
                &HSTRING::from(label),
                WS_VISIBLE | WS_CHILD | style,
                x,
                y,
                width,
                height,
                Some(hwnd),
                Some(HMENU(id as *mut _)),
                Some(instance),
                None,
            )?;
            SendMessageW(c, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
            Ok(c)
        };
        let label = WINDOW_STYLE::default();
        control(
            w!("STATIC"),
            "DST Drops    /    饥荒联机版直播掉落助手",
            90,
            16,
            13,
            490,
            25,
            label,
        )?;
        let output = control(
            w!("EDIT"),
            "",
            91,
            16,
            87,
            698,
            269,
            WS_BORDER
                | WS_VSCROLL
                | WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32),
        )?;
        control(
            w!("STATIC"),
            "房间号（留空自动选择，多个用逗号分隔）",
            92,
            16,
            366,
            500,
            24,
            label,
        )?;
        let input = control(
            w!("EDIT"),
            "",
            93,
            16,
            394,
            482,
            30,
            WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        )?;
        let list = control(
            w!("COMBOBOX"),
            "",
            100,
            16,
            435,
            698,
            275,
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
        )?;
        for (index, (_, title)) in BUTTONS.iter().enumerate() {
            let (x, y, width) = match index {
                0..=6 => (16 + index as i32 * 100, 45, 96),
                7 => (506, 393, 100),
                8 => (614, 393, 100),
                9 => (16, 478, 120),
                10 => (454, 478, 126),
                11 => (588, 478, 126),
                _ => (592, 7, 122),
            };
            control(w!("BUTTON"), title, index + 1, x, y, width, 33, WS_TABSTOP)?;
        }
        crate::tray::install(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        if SetTimer(Some(hwnd), 1, 1000, None) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        PostMessageW(Some(hwnd), ACTION, WPARAM(0), LPARAM(0))?;
        let mut msg = MSG::default();
        let mut previous = String::new();
        let mut rows = Vec::<Value>::new();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(windows::core::Error::from_thread()),
                0 => break,
                _ => (),
            }
            if msg.hwnd == hwnd
                && (msg.message == ACTION || msg.message == WM_TIMER && msg.wParam.0 == 1)
            {
                let id = if msg.message == ACTION {
                    msg.wParam.0
                } else {
                    0
                };
                if id == 100 {
                    let idx = SendMessageW(list, CB_GETCURSEL, None, None).0 as usize;
                    if let Some(room) = rows.get(idx).and_then(|r| r["id"].as_str()) {
                        SetWindowTextW(input, &HSTRING::from(room))?;
                    }
                }
                let mut buf = vec![0; GetWindowTextLengthW(input) as usize + 1];
                let n = GetWindowTextW(input, &mut buf);
                let rooms = String::from_utf16_lossy(&buf[..n as usize]);
                let action = BUTTONS.get(id.wrapping_sub(1)).map_or("", |b| b.0);
                let view = update(action, &rooms);
                let content = summary(&view);
                if previous != content && IsWindowVisible(hwnd).as_bool() {
                    SetWindowTextW(output, &HSTRING::from(&content))?;
                    previous = content;
                }
                if let Some(items) = view["listings"].as_array()
                    && *items != rows
                    && SendMessageW(list, CB_GETDROPPEDSTATE, None, None).0 == 0
                {
                    let selected = SendMessageW(list, CB_GETCURSEL, None, None).0;
                    SendMessageW(list, CB_RESETCONTENT, None, None);
                    rows.clone_from(items);
                    for row in &rows {
                        let s = |k: &str| row[k].as_str().unwrap_or("");
                        let title = HSTRING::from(format!(
                            "{}   {}   {}   {}",
                            s("id"),
                            s("status"),
                            s("name"),
                            s("title")
                        ));
                        SendMessageW(
                            list,
                            CB_ADDSTRING,
                            None,
                            Some(LPARAM(title.as_ptr() as isize)),
                        );
                    }
                    SendMessageW(list, CB_SETCURSEL, Some(WPARAM(selected as usize)), None);
                }
                continue;
            }
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let _ = DeleteObject(font.into());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_platform_time_separately_from_media() {
        let mut view = json!({"account":{"binding":1,"seconds":300},"signed":true,"enabled":true,"player":{"room":42,"elapsed":610}});
        let report = summary(&view);
        assert!(report.contains("平台累计 5 分"));
        assert!(report.contains("本地已接收 610 秒"));
        view["account"] = Value::Null;
        assert!(!summary(&view).contains("平台累计"));
    }
}
