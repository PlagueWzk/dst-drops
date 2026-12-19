use serde_json::{Value, json};
use windows::{
    Win32::{
        Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{HSTRING, PCWSTR, Result, w},
};

const ACTION: u32 = WM_APP + 2;
const AUTO_STOP: usize = 101;
const LOGIN_NOTICE: usize = 102;
const NOTICE_TIME: Duration = Duration::from_secs(5);
const BUTTONS: [(&str, &str); 12] = [
    ("login", "扫码登录"),
    ("refresh", "刷新"),
    ("binding", "绑定科雷"),
    ("rules", "活动规则"),
    ("details", "科雷详情"),
    ("steam", "Steam"),
    ("community", "其乐"),
    ("check", "检测房间"),
    ("select", "切换房间"),
    ("start", "开始挂机"),
    ("stop", "停止挂机"),
    ("reward", "奖励图片"),
];

#[path = "artwork.rs"]
mod artwork;
#[path = "dashboard.rs"]
mod dashboard;
use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};
use windows::Win32::UI::{
    Controls::{
        CB_SETCUEBANNER, EM_GETFIRSTVISIBLELINE, EM_GETLINECOUNT, EM_LINESCROLL, ShowScrollBar,
    },
    HiDpi::*,
};

#[derive(Default, PartialEq)]
struct Status {
    seconds: Option<u64>,
    enabled: bool,
    playback: String,
    title: String,
    badge: &'static str,
    countdown: String,
    period: String,
    account: String,
}

thread_local! {
    static NOTICE_FRAME: Cell<Option<(f32,f32)>> = const {Cell::new(None)};
    static STATUS: RefCell<Status> = RefCell::default();
    static ART: RefCell<artwork::Artwork> = RefCell::default();
}

#[derive(Clone, Copy)]
struct Layout {
    w: i32,
    h: i32,
    dpi: i32,
}

impl Layout {
    fn current(hwnd: HWND) -> Self {
        unsafe {
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let dpi = (GetDpiForWindow(hwnd) as i32)
                .min(r.right * 96 / 600)
                .min(r.bottom * 96 / 588)
                .max(1);
            Self {
                w: r.right * 96 / dpi,
                h: r.bottom * 96 / dpi,
                dpi,
            }
        }
    }

    fn notice_area(self) -> RECT {
        let px = |n: i32| (n * self.dpi + 48) / 96;
        RECT {
            left: px((self.w - 440) / 2),
            top: px(66),
            right: px((self.w + 440) / 2) + 2,
            bottom: px(172),
        }
    }

    fn bounds(self, id: i32) -> (i32, i32, i32, i32) {
        let Self { w, h, .. } = self;
        match id {
            1 => (w - 116, 15, 96, 32),
            2 => (w - 302, 15, 70, 32),
            3 => (w - 224, 15, 100, 32),
            4..=7 => (w - 414 + (id - 4) * 76, 212, 76, 30),
            12 => (w - 110, 212, 80, 30),
            8 => (w - 130, h - 144, 96, 32),
            9..=11 => (w - 340 + (id - 9) * 110, h - 44, 100, 34),
            101 => (w - 255, h - 175, 221, 26),
            91 => (117, 350, w - 151, h - 560),
            93 => (43, h - 139, w - 190, 22),
            100 => (34, h - 103, w - 68, 250),
            _ => unreachable!(),
        }
    }

    fn arrange(self, hwnd: HWND) {
        unsafe {
            let Ok(input) = GetDlgItem(Some(hwnd), 93) else {
                return;
            };
            let old = HFONT(SendMessageW(input, WM_GETFONT, None, None).0 as _);
            let px = |n: i32| (n * self.dpi + 48) / 96;
            let font = dashboard::font(px(15), false, w!("Microsoft YaHei UI"));
            for id in (1..=12).chain([91, 93, 100, 101]) {
                if let Ok(child) = GetDlgItem(Some(hwnd), id) {
                    let (x, y, w, h) = self.bounds(id);
                    SendMessageW(child, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
                    let _ = MoveWindow(child, px(x), px(y), px(w), px(h), true);
                    if id == 91 {
                        update_scrollbar(child);
                    }
                }
            }
            if !old.0.is_null() {
                let _ = DeleteObject(old.into());
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

fn update_scrollbar(output: HWND) {
    unsafe {
        let lines = SendMessageW(output, EM_GETLINECOUNT, None, None).0;
        let _ = ShowScrollBar(output, SB_VERT, lines > 1);
    }
}

#[derive(Clone, Copy)]
struct Notice {
    started: Instant,
    refreshed: Instant,
}

impl Notice {
    fn show(current: Option<Self>, now: Instant) -> Self {
        let started = current
            .filter(|n| now.duration_since(n.refreshed) < NOTICE_TIME)
            .map_or(now, |n| n.started);
        Self {
            started,
            refreshed: now,
        }
    }

    fn frame(self, now: Instant) -> (f32, f32) {
        let remaining = NOTICE_TIME.saturating_sub(now.duration_since(self.refreshed));
        let t = now
            .duration_since(self.started)
            .min(remaining)
            .as_secs_f32()
            / 0.26;
        let opacity = 1.0 - (1.0 - t.min(1.0)).powi(3);
        (opacity, remaining.as_secs_f32() / NOTICE_TIME.as_secs_f32())
    }
}

fn update_notice(hwnd: HWND, notice: Option<Notice>, now: Instant) {
    let frame = notice
        .map(|n| n.frame(now))
        .filter(|&(_, remaining)| remaining > 0.0);
    unsafe {
        if frame.is_none() {
            let _ = KillTimer(Some(hwnd), LOGIN_NOTICE);
        }
        let area = Layout::current(hwnd).notice_area();
        NOTICE_FRAME.set(frame);
        let _ = InvalidateRect(Some(hwnd), Some(&area), false);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != WM_DESTROY && crate::tray::handle(hwnd, msg, lp) {
        return LRESULT(0);
    }
    unsafe {
        match msg {
            WM_GETMINMAXINFO => {
                let dpi = GetDpiForWindow(hwnd) as i32;
                let info = &mut *(lp.0 as *mut MINMAXINFO);
                info.ptMinTrackSize = POINT {
                    x: (620 * dpi / 96).min(800),
                    y: (636 * dpi / 96).min(580),
                };
                return LRESULT(0);
            }
            WM_SIZE if wp.0 != SIZE_MINIMIZED as usize => {
                Layout::current(hwnd).arrange(hwnd);
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                let r = &*(lp.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
                Layout::current(hwnd).arrange(hwnd);
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                STATUS.with_borrow(|s| {
                    ART.with_borrow(|art| dashboard::paint(hwnd, Layout::current(hwnd), s, art))
                });
                return LRESULT(0);
            }
            WM_DRAWITEM => {
                let item = &*(lp.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT);
                STATUS
                    .with_borrow(|s| dashboard::button(item, Layout::current(hwnd).dpi, s.enabled));
                return LRESULT(1);
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                let dc = HDC(wp.0 as _);
                SetTextColor(dc, COLORREF(0x58432d));
                SetBkColor(dc, COLORREF(0xffffff));
                return LRESULT(GetStockObject(WHITE_BRUSH).0 as isize);
            }
            WM_DESTROY => {
                crate::tray::handle(hwnd, msg, lp);
                if let Ok(input) = GetDlgItem(Some(hwnd), 93) {
                    let f = HFONT(SendMessageW(input, WM_GETFONT, None, None).0 as _);
                    let _ = DeleteObject(f.into());
                }
            }
            _ => (),
        }
        if msg == WM_COMMAND {
            let id = wp.0 & 0xffff;
            if ((1..=BUTTONS.len()).contains(&id) || id == AUTO_STOP) && wp.0 >> 16 == 0
                || id == 100 && wp.0 >> 16 == CBN_SELCHANGE as usize
            {
                let _ = PostMessageW(Some(hwnd), ACTION, WPARAM(id), LPARAM(0));
            }
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

fn account_label(v: &Value) -> String {
    let a = &v["account"];
    if v["login"] == true {
        "请用哔哩哔哩 App 扫码并确认登录".into()
    } else if v["signed"] != true {
        "尚未登录，请扫码登录后开始挂机".into()
    } else if a.is_null() {
        if v["accountBusy"] == true {
            "正在查询账号进度…"
        } else {
            "账号查询失败，请刷新"
        }
        .into()
    } else if a["binding"] == 1
        && let Some(seconds) = a["seconds"].as_u64()
    {
        format!(
            "已绑定科雷    ·    平台累计 {} 分 {:02} 秒",
            seconds / 60,
            seconds % 60
        )
    } else {
        crate::progress::describe(
            &json!({"code":0,"bind_status":a["binding"],"duration":a["seconds"]}),
        )
        .unwrap_or_else(|e| e)
    }
}

impl Status {
    fn from_view(v: &Value) -> Self {
        let campaign = &v["campaign"];
        let phase = v["phase"].as_str().unwrap_or("");
        let (badge, countdown) = match phase {
            "Active" => (
                "进行中",
                format!(
                    "剩余 {}",
                    crate::campaign::duration(
                        (campaign["end"].as_i64().unwrap() - crate::campaign::now()).max(0)
                    )
                ),
            ),
            "Upcoming" => (
                "即将开始",
                format!(
                    "距开始 {}",
                    crate::campaign::duration(
                        (campaign["start"].as_i64().unwrap() - crate::campaign::now()).max(0)
                    )
                ),
            ),
            "Ended" => ("已结束", "最近一期".into()),
            "Idle" => ("暂无活动", String::new()),
            _ => ("待确认", String::new()),
        };
        let period = if let (Some(start), Some(end)) =
            (campaign["start"].as_i64(), campaign["end"].as_i64())
        {
            format!(
                "{}    至    {}",
                crate::campaign::beijing(start),
                crate::campaign::beijing(end)
            )
        } else {
            "暂未公布".into()
        };
        let enabled = v["enabled"] == true;
        let playback = if v["completed"] == true {
            "全部时长达标 · 已自动停止".into()
        } else if !enabled {
            "挂机已停止".into()
        } else if let Some(room) = v["player"]["room"].as_u64() {
            format!("房间 {room}  ·  本地已接收 {} 秒", v["player"]["elapsed"])
        } else if v["running"] == true {
            "正在连接直播…".into()
        } else if v["retry"].as_i64().unwrap_or(0) > crate::campaign::now() {
            "等待重试…".into()
        } else {
            "挂机已开启  ·  等待中".into()
        };
        Self {
            enabled,
            playback,
            badge,
            countdown,
            period,
            title: campaign["name"].as_str().unwrap_or("科雷掉落活动").into(),
            account: account_label(v),
            seconds: if v["signed"] == true && v["login"] != true && v["account"]["binding"] == 1 {
                v["account"]["seconds"].as_u64()
            } else {
                None
            },
        }
    }
}

fn summary(v: &Value) -> String {
    let mut lines = Vec::new();
    if v["completed"] == true {
        lines.push("B 站观看时长已达标，已暂停定时查询。请在游戏内确认奖励到账。".into());
    }
    for k in ["error", "campaignError", "listError", "report"] {
        if let Some(s) = v[k].as_str().filter(|s| !s.is_empty()) {
            lines.push(s.to_owned());
        }
    }
    if v["checking"] == true {
        lines.push("正在检测房间…".into())
    }
    if let Some(room) = v["noProgressRoom"].as_u64() {
        lines.push(format!("房间 {room} 的平台时长未增长，已重新选房"))
    }
    if v["usingRecommendations"] == true {
        lines.push("已改用活动推荐房间".into())
    }
    if v["enabled"] == true && v["running"] != true {
        lines.push("等待活动有效及账号绑定确认".into())
    }
    if v["steamError"] == true || v["communityError"] == true {
        lines.push("部分预告查询失败，保留上次结果".into())
    }
    if !matches!(v["phase"].as_str(), Some("Active" | "Upcoming"))
        && let Some(s) = v["status"].as_str()
    {
        lines.push(s.to_owned());
    }
    if let Some(news) = v["news"].as_str().filter(|s| !s.is_empty()) {
        lines.push(news.into());
    }
    if v["account"]["binding"] == 1 && v["completed"] != true {
        lines.push("平台时长未标明活动期次，请在游戏内确认奖励到账。".into());
    } else if lines.is_empty() {
        lines.push("观看时长以 B 站统计为准，奖励到账请在游戏内确认。".into());
    }
    lines.join("\n").replace('\n', "\r\n")
}

pub fn run(mut update: impl FnMut(&str, &str) -> Value) -> Result<()> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut work = RECT::default();
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )?;
        let dpi = GetDpiForSystem() as i32;
        let width = (860 * dpi / 96).min(work.right - work.left - 24);
        let height = (682 * dpi / 96).min(work.bottom - work.top - 24);
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), PCWSTR(std::ptr::without_provenance(1)))?,
            lpszClassName: w!("DstDropsWindow"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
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
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (work.left + work.right - width) / 2,
            (work.top + work.bottom - height) / 2,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )?;
        let control = |kind: PCWSTR, label: &str, id: usize, style: WINDOW_STYLE| {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                kind,
                &HSTRING::from(label),
                WS_VISIBLE | WS_CHILD | WS_TABSTOP | style,
                0,
                0,
                0,
                0,
                Some(hwnd),
                Some(HMENU(id as *mut _)),
                Some(instance),
                None,
            )
        };
        let output = control(
            w!("EDIT"),
            "",
            91,
            WS_VSCROLL | WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32),
        )?;
        let input = control(w!("EDIT"), "", 93, WINDOW_STYLE(ES_AUTOHSCROLL as u32))?;
        let auto_stop = control(
            w!("BUTTON"),
            "全部奖励时长达标后自动停止",
            AUTO_STOP,
            WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        )?;
        let list = control(
            w!("COMBOBOX"),
            "",
            100,
            WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
        )?;
        let mut list_hint = String::new();
        let mut notice: Option<Notice> = None;
        for (index, (_, title)) in BUTTONS.iter().enumerate() {
            control(
                w!("BUTTON"),
                title,
                index + 1,
                WINDOW_STYLE(BS_OWNERDRAW as u32),
            )?;
        }
        Layout::current(hwnd).arrange(hwnd);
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
            if msg.hwnd == hwnd && msg.message == WM_TIMER && msg.wParam.0 == LOGIN_NOTICE {
                let now = Instant::now();
                notice = notice.filter(|n| now.duration_since(n.refreshed) < NOTICE_TIME);
                update_notice(hwnd, notice, now);
                continue;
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
                let action = if id == AUTO_STOP {
                    if SendMessageW(auto_stop, BM_GETCHECK, None, None).0 == 1 {
                        "autoStopOn"
                    } else {
                        "autoStopOff"
                    }
                } else {
                    BUTTONS.get(id.wrapping_sub(1)).map_or("", |b| b.0)
                };
                let view = update(action, &rooms);
                if view["loginWarning"] == true {
                    let now = Instant::now();
                    notice = Some(Notice::show(notice, now));
                    SetTimer(Some(hwnd), LOGIN_NOTICE, 15, None);
                    update_notice(hwnd, notice, now);
                } else if action == "login" && notice.take().is_some() {
                    update_notice(hwnd, None, Instant::now());
                }
                let content = summary(&view);
                let status = Status::from_view(&view);
                let enabled = status.enabled;
                let artwork_changed = ART.with_borrow_mut(|art| {
                    art.update(&view["campaign"]["images"], action == "refresh")
                });
                STATUS.with_borrow_mut(|s| {
                    if *s != status || artwork_changed {
                        if s.enabled != enabled {
                            for id in [10, 11] {
                                if let Ok(button) = GetDlgItem(Some(hwnd), id) {
                                    let _ = InvalidateRect(Some(button), None, false);
                                }
                            }
                        }
                        let redraw_cards = artwork_changed || s.seconds != status.seconds;
                        *s = status;
                        let mut area = RECT::default();
                        let _ = GetClientRect(hwnd, &mut area);
                        if !redraw_cards {
                            area.top = Layout::current(hwnd).dpi * 200 / 96;
                        }
                        let _ = InvalidateRect(Some(hwnd), Some(&area), false);
                    }
                });
                if previous != content && IsWindowVisible(hwnd).as_bool() {
                    let line = SendMessageW(output, EM_GETFIRSTVISIBLELINE, None, None);
                    SetWindowTextW(output, &HSTRING::from(&content))?;
                    update_scrollbar(output);
                    if line.0 > 0 {
                        SendMessageW(output, EM_LINESCROLL, None, Some(LPARAM(line.0)));
                    }
                    previous = content;
                }
                let hint = if view["listError"].is_string() {
                    "推荐加载失败，请点击右上角刷新".into()
                } else if let Some(n) = view["listings"].as_array().map(Vec::len).filter(|n| *n > 0)
                {
                    format!("选择活动推荐直播间（{n} 个）")
                } else if view["listing"] == true {
                    "正在获取活动推荐直播间…".into()
                } else {
                    "暂无推荐直播间，可手动输入房间号".into()
                };
                if hint != list_hint {
                    list_hint = hint;
                    SendMessageW(
                        list,
                        CB_SETCUEBANNER,
                        None,
                        Some(LPARAM(HSTRING::from(&list_hint).as_ptr() as isize)),
                    );
                }
                if let Some(items) = view["listings"].as_array()
                    && *items != rows
                    && (rows.is_empty()
                        || SendMessageW(list, CB_GETDROPPEDSTATE, None, None).0 == 0)
                {
                    let selected = SendMessageW(list, CB_GETCURSEL, None, None).0;
                    let selected_id = rows.get(selected as usize).map(|r| r["id"].clone());
                    let selected = items
                        .iter()
                        .position(|r| Some(&r["id"]) == selected_id.as_ref())
                        .unwrap_or(usize::MAX);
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
                    SendMessageW(list, CB_SETCURSEL, Some(WPARAM(selected)), None);
                }
                continue;
            }
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        ART.set(Default::default());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_warning_extends_one_animation_without_replaying_entry() {
        let start = Instant::now();
        let first = Notice::show(None, start);
        assert_eq!(first.frame(start), (0.0, 1.0));
        let again = start + Duration::from_secs(3);
        let second = Notice::show(Some(first), again);
        assert_eq!(second.frame(again), (1.0, 1.0));
        assert_eq!(second.frame(start + NOTICE_TIME).0, 1.0);
        assert_eq!(second.frame(again + NOTICE_TIME), (0.0, 0.0));
    }

    #[test]
    fn controls_fit_compact_and_wide_windows() {
        for (w, h) in [(600, 588), (844, 597), (1920, 1080)] {
            let layout = Layout { w, h, dpi: 96 };
            let mut rects = Vec::new();
            for id in (1..=12).chain([91, 93, 100, 101]) {
                let (x, y, width, height) = layout.bounds(id);
                // The combo box height includes its open dropdown.
                let height = if id == 100 { 28 } else { height };
                assert!(
                    x >= 0
                        && y >= 0
                        && width > 0
                        && height > 0
                        && x + width <= w
                        && y + height <= h
                );
                for &(left, top, right, bottom) in &rects {
                    assert!(x >= right || y >= bottom || x + width <= left || y + height <= top);
                }
                rects.push((x, y, x + width, y + height));
            }
        }
    }

    #[test]
    fn ended_campaign_keeps_its_title_and_separates_new_previews() {
        let v = json!({"campaign":{"name":"Skittering Bird Trap","start":1792688400,"end":1795107600},"phase":"Ended","status":"社区预计掉落","signed":true,"account":{"binding":0,"seconds":600}});
        let status = Status::from_view(&v);
        assert_eq!(status.badge, "已结束");
        assert_eq!(status.title, "Skittering Bird Trap");
        assert_eq!(status.seconds, None);
        assert!(summary(&v).contains("社区预计掉落"));
    }

    #[test]
    fn reports_platform_time_separately_from_media() {
        let mut view = json!({"account":{"binding":1,"seconds":300},"signed":true,"enabled":true,"player":{"room":42,"elapsed":610}});
        let report = Status::from_view(&view);
        assert!(report.account.contains("平台累计 5 分"));
        assert!(report.playback.contains("本地已接收 610 秒"));
        view["account"] = Value::Null;
        assert!(!Status::from_view(&view).account.contains("平台累计"));
    }
}
