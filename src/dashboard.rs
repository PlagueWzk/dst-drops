use super::*;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED};

const BG: u32 = 0xf2f5fa;
const WHITE: u32 = 0xffffff;
const INK: u32 = 0x192940;
const MUTED: u32 = 0x536780;
const BLUE: u32 = 0x2266d5;
const LINE: u32 = 0xdbe3ef;

fn color(rgb: u32) -> COLORREF {
    COLORREF(rgb.swap_bytes() >> 8)
}

pub(super) fn font(size: i32, bold: bool, face: PCWSTR) -> HFONT {
    unsafe {
        CreateFontW(
            -size,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            face,
        )
    }
}

struct Canvas {
    dc: HDC,
    dpi: i32,
}

impl Canvas {
    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }

    fn panel(&self, x: i32, y: i32, w: i32, h: i32, r: i32, fill: u32, edge: u32) {
        unsafe {
            let old_brush = SelectObject(self.dc, GetStockObject(DC_BRUSH));
            let old_pen = SelectObject(self.dc, GetStockObject(DC_PEN));
            SetDCBrushColor(self.dc, color(fill));
            SetDCPenColor(self.dc, color(edge));
            let d = self.px(r * 2);
            let _ = RoundRect(
                self.dc,
                self.px(x),
                self.px(y),
                self.px(x + w),
                self.px(y + h),
                d,
                d,
            );
            SelectObject(self.dc, old_pen);
            SelectObject(self.dc, old_brush);
        }
    }

    fn text(
        &self,
        s: &str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        size: i32,
        rgb: u32,
        align: DRAW_TEXT_FORMAT,
    ) {
        // DrawTextW can dereference the slice pointer even when its length is zero.
        if s.is_empty() {
            return;
        }
        unsafe {
            let icon = s
                .chars()
                .next()
                .is_some_and(|ch| ('\u{e000}'..='\u{f8ff}').contains(&ch));
            let face = if icon {
                w!("Segoe MDL2 Assets")
            } else {
                w!("Microsoft YaHei UI")
            };
            let f = font(self.px(size), !icon && size >= 16, face);
            let old = SelectObject(self.dc, f.into());
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, color(rgb));
            let mut rect = RECT {
                left: self.px(x),
                top: self.px(y),
                right: self.px(x + w),
                bottom: self.px(y + h),
            };
            DrawTextW(
                self.dc,
                &mut s.encode_utf16().collect::<Vec<_>>(),
                &mut rect,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | align,
            );
            SelectObject(self.dc, old);
            let _ = DeleteObject(f.into());
        }
    }
}

pub(super) fn button(item: &DRAWITEMSTRUCT, dpi: i32, enabled: bool) {
    let c = Canvas { dc: item.hDC, dpi };
    let id = item.CtlID as usize;
    let w = item.rcItem.right * 96 / dpi;
    let h = item.rcItem.bottom * 96 / dpi;
    let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
    let primary = if enabled { 11 } else { 10 };
    let (fill, ink, edge) = match id {
        i if i == primary => (if enabled { 0xc24151 } else { BLUE }, WHITE, None),
        4..=7 | 12 => (WHITE, BLUE, None),
        1 => (0xe8f1ff, 0x195bc2, None),
        _ => (WHITE, INK, Some(0xcdd9e9)),
    };
    let fill = if pressed {
        if id == primary { INK } else { 0xd6e6ff }
    } else {
        fill
    };
    unsafe {
        FillRect(c.dc, &item.rcItem, HBRUSH(GetStockObject(WHITE_BRUSH).0));
    }
    c.panel(0, 0, w, h, 6, fill, edge.unwrap_or(fill));
    c.text(BUTTONS[id - 1].1, 0, 0, w, h, 14, ink, DT_CENTER);
    if item.itemState.0 & ODS_FOCUS.0 != 0 {
        unsafe {
            let mut r = item.rcItem;
            let _ = InflateRect(&mut r, -3, -3);
            let _ = DrawFocusRect(c.dc, &r);
        }
    }
}

fn login_notice(parent: &Canvas, w: i32, opacity: f32, remaining: f32) {
    unsafe {
        let dpi = parent.dpi;
        let x = parent.px((w - 440) / 2);
        let y = parent.px(68) + (parent.px(18) as f32 * opacity).round() as i32;
        let (width, height) = (parent.px(440), parent.px(84));
        let dc = CreateCompatibleDC(Some(parent.dc));
        let bitmap = CreateCompatibleBitmap(parent.dc, width, height);
        let old = SelectObject(dc, bitmap.into());
        let c = Canvas { dc, dpi };
        let amber = 0xffbf52;
        let _ = BitBlt(dc, 0, 0, width, height, Some(parent.dc), x, y, SRCCOPY);
        c.panel(0, 0, 440, 84, 12, INK, 0x354964);
        c.panel(17, 20, 40, 40, 20, 0x493a2e, 0x735535);
        c.text("\u{e7ba}", 17, 19, 40, 40, 22, amber, DT_CENTER);
        c.text(
            "B 站未登录，无法累计观看时长",
            72,
            11,
            354,
            30,
            17,
            WHITE,
            DT_LEFT,
        );
        c.text(
            "请先点击右上角「扫码登录」，再开始挂机。",
            72,
            42,
            354,
            25,
            14,
            0xd6e3f5,
            DT_LEFT,
        );
        c.panel(12, 80, 416, 4, 2, 0x374963, 0x374963);
        c.panel(
            12,
            80,
            (416.0 * remaining).round() as i32,
            4,
            2,
            amber,
            amber,
        );
        let _ = AlphaBlend(
            parent.dc,
            x,
            y,
            width,
            height,
            dc,
            0,
            0,
            width,
            height,
            BLENDFUNCTION {
                SourceConstantAlpha: (opacity * 255.0).round() as u8,
                ..Default::default()
            },
        );
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
    }
}

// Cache only the unobscured background under the notice while it is animating.
thread_local! {
    static NOTICE_BACKGROUND: Cell<Option<HBITMAP>> = const { Cell::new(None) };
}

pub(super) fn paint(hwnd: HWND, layout: Layout, s: &Status, art: &artwork::Artwork) {
    let Layout { w, h, dpi } = layout;
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let target = BeginPaint(hwnd, &mut ps);
        let dc = CreateCompatibleDC(Some(target));
        let c = Canvas { dc, dpi };
        let area = layout.notice_area();
        let frame = NOTICE_FRAME.get();
        let mut cached = NOTICE_BACKGROUND.take();
        let animation_only = ps.rcPaint == area && cached.is_some();
        let (width, height) = if animation_only {
            (area.right, area.bottom)
        } else {
            (c.px(w + 1), c.px(h + 1))
        };
        let bitmap = CreateCompatibleBitmap(target, width, height);
        let old = SelectObject(dc, bitmap.into());
        if !animation_only {
            draw_background(hwnd, layout, &c, s, art, ps.rcPaint.top);
        }
        if ps.rcPaint.top < area.bottom && ps.rcPaint.bottom > area.top {
            let (x, y) = (area.left, area.top);
            let (bw, bh) = (area.right - x, area.bottom - y);
            let layer = CreateCompatibleDC(Some(dc));
            if animation_only {
                let saved = SelectObject(layer, cached.unwrap().into());
                let _ = BitBlt(dc, x, y, bw, bh, Some(layer), 0, 0, SRCCOPY);
                SelectObject(layer, saved);
            } else if frame.is_some() {
                let background = CreateCompatibleBitmap(dc, bw, bh);
                let saved = SelectObject(layer, background.into());
                let _ = BitBlt(layer, 0, 0, bw, bh, Some(dc), x, y, SRCCOPY);
                SelectObject(layer, saved);
                if let Some(previous) = cached.replace(background) {
                    let _ = DeleteObject(previous.into());
                }
            }
            let _ = DeleteDC(layer);
            if let Some((opacity, remaining)) = frame {
                login_notice(&c, w, opacity, remaining);
            }
        }
        if frame.is_some() {
            NOTICE_BACKGROUND.set(cached);
        } else if let Some(previous) = cached {
            let _ = DeleteObject(previous.into());
        }
        let _ = BitBlt(target, 0, 0, width, height, Some(dc), 0, 0, SRCCOPY);
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        let _ = EndPaint(hwnd, &ps);
    }
}

fn draw_background(
    hwnd: HWND,
    layout: Layout,
    c: &Canvas,
    s: &Status,
    art: &artwork::Artwork,
    top: i32,
) {
    let Layout { w, h, .. } = layout;
    let dc = c.dc;
    unsafe {
        c.panel(0, 0, w + 1, h + 1, 0, BG, BG);
        c.panel(0, 0, w + 1, 62, 0, WHITE, WHITE);
        let icon = HICON(GetClassLongPtrW(hwnd, GCLP_HICON) as *mut _);
        let _ = DrawIconEx(
            dc,
            c.px(20),
            c.px(13),
            icon,
            c.px(36),
            c.px(36),
            0,
            None,
            DI_NORMAL,
        );
        c.text("DST Drops", 67, 0, 135, 62, 22, INK, DT_LEFT);
        if w >= 730 {
            c.text(
                "饥荒联机版直播掉落助手",
                207,
                2,
                210,
                60,
                14,
                MUTED,
                DT_LEFT,
            );
        }

        if top < c.px(190) {
            for (i, (name, minutes)) in crate::progress::REWARDS.into_iter().enumerate() {
                let (accent, tint, glyph) = [
                    (BLUE, 0xe9f2ff, "\u{e77b}"),
                    (0x008674, 0xe2f7f2, "\u{eb9f}"),
                    (0x8150cf, 0xf3edff, "\u{e735}"),
                ][i];
                let i = i as i32;
                let x = 18 + (w - 24) * i / 3;
                let width = 18 + (w - 24) * (i + 1) / 3 - x - 12;
                c.panel(x, 76, width, 114, 10, WHITE, LINE);
                let size = (width - 126).clamp(56, 82);
                let top = 126 - size / 2;
                if !art.draw(i as usize, dc, c.px(x + 11), c.px(top), c.px(size)) {
                    c.panel(x + 11, top, size, size, 10, tint, tint);
                    c.text(glyph, x + 11, top, size, size, 24, accent, DT_CENTER);
                }
                let left = x + size + 21;
                let space = width - size - 27;
                c.text(name, left, 90, space, 24, 17, INK, DT_LEFT);
                c.text(
                    &format!("观看 {minutes} 分钟"),
                    left,
                    115,
                    space,
                    22,
                    13,
                    MUTED,
                    DT_LEFT,
                );
                let goal = minutes * 60;
                let track = width - 28;
                c.panel(x + 14, 171, track, 6, 3, 0xe8eef6, 0xe8eef6);
                let label = match s.seconds {
                    Some(seconds) => {
                        let fill = (seconds.min(goal) * track as u64 / goal) as i32;
                        if fill > 0 {
                            c.panel(x + 14, 171, fill, 6, 3, accent, accent);
                        }
                        if seconds >= goal {
                            "时长达标".into()
                        } else {
                            format!(
                                "还差 {} 分 {:02} 秒",
                                (goal - seconds) / 60,
                                (goal - seconds) % 60
                            )
                        }
                    }
                    None => "时长待查询".into(),
                };
                c.text(&label, left, 138, space, 22, 13, accent, DT_LEFT);
            }
        }
        c.panel(18, 204, w - 36, h - 400, 10, WHITE, LINE);
        c.text("活动动态", 34, 205, 100, 44, 16, INK, DT_LEFT);
        c.panel(34, 248, w - 68, 1, 0, LINE, LINE);
        let (ink, bg) = match s.badge {
            "进行中" => (0x00775f, 0xe0f6ed),
            "即将开始" => (BLUE, 0xe9f2ff),
            _ => (MUTED, BG),
        };
        c.panel(34, 260, 74, 26, 7, bg, bg);
        c.text(s.badge, 34, 260, 74, 26, 14, ink, DT_CENTER);
        c.text(&s.title, 120, 254, w - 366, 38, 19, INK, DT_LEFT);
        c.text(&s.countdown, w - 246, 254, 212, 38, 15, ink, DT_RIGHT);
        c.text("北京时间", 34, 293, 80, 25, 14, MUTED, DT_LEFT);
        c.text(&s.period, 120, 293, w - 155, 25, 14, INK, DT_LEFT);
        c.text("B 站账号", 34, 320, 80, 25, 14, MUTED, DT_LEFT);
        c.text(&s.account, 120, 320, w - 155, 25, 14, INK, DT_LEFT);
        c.text("消息提示", 34, 347, 80, 25, 14, MUTED, DT_LEFT);
        c.panel(18, h - 184, w - 36, 118, 10, WHITE, LINE);
        c.text("直播间", 34, h - 181, 70, 36, 16, INK, DT_LEFT);
        c.text(
            "留空自动选房，多个用逗号分隔",
            102,
            h - 180,
            w - 362,
            36,
            13,
            MUTED,
            DT_LEFT,
        );
        c.panel(34, h - 144, w - 172, 32, 6, WHITE, 0xcdd9e9);
        c.panel(0, h - 54, w + 1, 55, 0, WHITE, WHITE);
        c.text(&s.playback, 20, h - 54, w - 370, 54, 14, INK, DT_LEFT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_paint_before_campaign_loads() {
        unsafe {
            let dc = CreateCompatibleDC(None);
            assert!(!dc.0.is_null());
            let canvas = Canvas { dc, dpi: 144 };
            let status = Status::default();
            canvas.text(status.badge, 34, 260, 74, 26, 14, INK, DT_CENTER);
            canvas.text(&status.countdown, 354, 254, 212, 38, 15, INK, DT_RIGHT);
            let _ = DeleteDC(dc);
        }
    }
}
