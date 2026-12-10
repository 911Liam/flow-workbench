use std::mem::size_of;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::{Dwm::*, Gdi::*};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED};

pub const SURFACE: COLORREF = rgb(242, 246, 251);
pub const INK: COLORREF = rgb(29, 43, 62);
pub const MUTED: COLORREF = rgb(74, 92, 116);
pub const FIELD: COLORREF = rgb(255, 255, 255);
pub const ACCENT: COLORREF = rgb(19, 83, 169);
const SELECTED: COLORREF = rgb(222, 235, 255);
pub const BORDER: COLORREF = rgb(202, 219, 240);
const PRESSED: COLORREF = rgb(211, 228, 250);

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

pub fn scale(value: i32, dpi: i32) -> i32 {
    value * dpi / 96
}

pub struct Brush(pub HBRUSH);

impl Brush {
    pub unsafe fn new(color: COLORREF) -> Self {
        Self(CreateSolidBrush(color))
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.0 .0));
        }
    }
}

pub struct Font(pub HFONT);

impl Font {
    pub unsafe fn new(dpi: i32) -> Self {
        Self(CreateFontW(
            -scale(14, dpi),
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
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        ))
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.0 .0));
        }
    }
}

pub unsafe fn style_frame(window: HWND) {
    let corner = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(
        window,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&corner as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
        size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
    );
    for (attribute, color) in [
        (DWMWA_CAPTION_COLOR, SURFACE),
        (DWMWA_TEXT_COLOR, INK),
        (DWMWA_BORDER_COLOR, BORDER),
    ] {
        let _ = DwmSetWindowAttribute(
            window,
            attribute,
            (&color as *const COLORREF).cast(),
            size_of::<COLORREF>() as u32,
        );
    }
}

pub enum Button {
    Segment,
    Filter,
    Action,
    Icon,
    Close,
}

pub unsafe fn button(
    draw: &DRAWITEMSTRUCT,
    title: &str,
    checked: bool,
    dpi: i32,
    kind: Button,
    hover: bool,
) {
    let rect = draw.rcItem;
    let pressed = draw.itemState.0 & ODS_SELECTED.0 != 0;
    let focused = draw.itemState.0 & ODS_FOCUS.0 != 0;
    let disabled = draw.itemState.0 & ODS_DISABLED.0 != 0;
    let field_icon = matches!(kind, Button::Icon) && title == "×";
    let backdrop = if field_icon { FIELD } else { SURFACE };
    FillRect(draw.hDC, &rect, Brush::new(backdrop).0);
    let emphasis = checked || focused;
    let (fill, border, ink) = if disabled {
        (backdrop, backdrop, MUTED)
    } else if matches!(kind, Button::Close) && (pressed || hover) {
        (rgb(252, 226, 229), rgb(246, 205, 211), rgb(165, 48, 64))
    } else if pressed || checked {
        (if pressed { PRESSED } else { SELECTED }, ACCENT, ACCENT)
    } else if hover || focused {
        (SELECTED, if focused { ACCENT } else { BORDER }, INK)
    } else if matches!(kind, Button::Filter | Button::Action) {
        (FIELD, BORDER, INK)
    } else {
        (backdrop, backdrop, MUTED)
    };
    rounded(draw.hDC, &rect, fill, border, scale(14, dpi));
    if matches!(kind, Button::Segment) && emphasis {
        let inset = scale(16, dpi);
        let bottom = rect.bottom - scale(3, dpi);
        let bar = RECT {
            left: rect.left + inset,
            right: rect.right - inset,
            top: bottom - scale(2, dpi),
            bottom,
        };
        FillRect(draw.hDC, &bar, Brush::new(ACCENT).0);
    }
    text(
        draw.hDC,
        title,
        rect,
        ink,
        DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
}

pub unsafe fn search_frame(hdc: HDC, rect: &RECT, dpi: i32, focused: bool) {
    rounded(
        hdc,
        rect,
        FIELD,
        if focused { ACCENT } else { BORDER },
        scale(14, dpi),
    );
}

pub unsafe fn search_icon(hdc: HDC, x: i32, y: i32, dpi: i32) {
    let px = |value| scale(value, dpi);
    let pen = CreatePen(PS_SOLID, px(2), MUTED);
    let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
    let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
    let _ = Ellipse(hdc, x, y, x + px(12), y + px(12));
    let _ = MoveToEx(hdc, x + px(10), y + px(10), None);
    let _ = LineTo(hdc, x + px(15), y + px(15));
    let _ = SelectObject(hdc, old_brush);
    let _ = SelectObject(hdc, old_pen);
    let _ = DeleteObject(HGDIOBJ(pen.0));
}
pub unsafe fn tile_background(hdc: HDC, rect: &RECT, dpi: i32, selected: bool) {
    rounded(
        hdc,
        rect,
        if selected { SELECTED } else { FIELD },
        if selected { ACCENT } else { BORDER },
        scale(14, dpi),
    );
}

unsafe fn rounded(hdc: HDC, rect: &RECT, fill: COLORREF, border: COLORREF, radius: i32) {
    let brush = Brush::new(fill);
    let pen = CreatePen(PS_SOLID, 1, border);
    let old_brush = SelectObject(hdc, HGDIOBJ(brush.0 .0));
    let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
    let _ = RoundRect(
        hdc,
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
        radius,
        radius,
    );
    let _ = SelectObject(hdc, old_pen);
    let _ = SelectObject(hdc, old_brush);
    let _ = DeleteObject(HGDIOBJ(pen.0));
}

pub unsafe fn text(
    hdc: HDC,
    title: &str,
    mut rect: RECT,
    color: COLORREF,
    flags: DRAW_TEXT_FORMAT,
) {
    let mut title: Vec<u16> = title.encode_utf16().collect();
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, color);
    DrawTextW(hdc, &mut title, &mut rect, DT_CENTER | DT_NOPREFIX | flags);
}

pub unsafe fn name_lines(hdc: HDC, title: &str, hits: &[usize], bounds: RECT, dpi: i32) {
    let chars: Vec<char> = title.chars().collect();
    let width = bounds.right - bounds.left;
    let line_height = scale(17, dpi);
    let fit =
        |line: &[(char, Option<usize>)]| measure(hdc, line.iter().map(|(ch, _)| *ch)) <= width;
    let name: Vec<_> = chars
        .iter()
        .copied()
        .enumerate()
        .map(|(i, ch)| (ch, Some(i)))
        .collect();
    if fit(&name) {
        draw_line(hdc, &name, hits, bounds, bounds.top);
        return;
    }
    let end = (1..=name.len())
        .take_while(|&i| fit(&name[..i]))
        .last()
        .unwrap_or(1);
    let word_end = chars[..end]
        .iter()
        .rposition(|ch| ch.is_whitespace())
        .filter(|&index| index * 2 >= end)
        .unwrap_or(end);
    draw_line(hdc, &name[..word_end], hits, bounds, bounds.top);
    let mut second = &name[word_end..];
    while second.first().is_some_and(|(ch, _)| ch.is_whitespace()) {
        second = &second[1..];
    }
    let mut tail = second.to_vec();
    if !fit(second) {
        // Preserve a version, architecture or module suffix when clipping the second line.
        let suffix = second
            .iter()
            .rposition(|(ch, _)| ch.is_whitespace())
            .map_or(second.len() / 2, |i| i + 1);
        let mut start = suffix;
        while start < second.len()
            && !fit(&[('…', None)]
                .into_iter()
                .chain(second[start..].iter().copied())
                .collect::<Vec<_>>())
        {
            start += 1;
        }
        tail = vec![('…', None)];
        tail.extend_from_slice(&second[start..]);
        for &ch in &second[..start] {
            tail.insert(tail.iter().position(|(ch, _)| *ch == '…').unwrap_or(0), ch);
            if !fit(&tail) {
                let ellipsis = tail
                    .iter()
                    .position(|item| *item == ('…', None))
                    .unwrap_or(1);
                tail.remove(ellipsis - 1);
                break;
            }
        }
    }
    draw_line(hdc, &tail, hits, bounds, bounds.top + line_height);
}

unsafe fn measure(hdc: HDC, text: impl Iterator<Item = char>) -> i32 {
    let chars: Vec<u16> = text.collect::<String>().encode_utf16().collect();
    let mut size = windows::Win32::Foundation::SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &chars, &mut size);
    size.cx
}

unsafe fn draw_line(
    hdc: HDC,
    line: &[(char, Option<usize>)],
    hits: &[usize],
    bounds: RECT,
    top: i32,
) {
    let width = measure(hdc, line.iter().map(|(ch, _)| *ch));
    let mut left = (bounds.left + (bounds.right - bounds.left - width) / 2).max(bounds.left);
    let mut remaining = line;
    SetBkMode(hdc, TRANSPARENT);
    while let Some((_, index)) = remaining.first() {
        let matched = index.is_some_and(|index| hits.contains(&index));
        let end = remaining
            .iter()
            .position(|(_, index)| index.is_some_and(|index| hits.contains(&index)) != matched)
            .unwrap_or(remaining.len());
        let chunk: Vec<u16> = remaining[..end]
            .iter()
            .map(|(ch, _)| *ch)
            .collect::<String>()
            .encode_utf16()
            .collect();
        SetTextColor(hdc, if matched { ACCENT } else { INK });
        let _ = ExtTextOutW(
            hdc,
            left,
            top,
            ETO_CLIPPED,
            Some(&bounds),
            PCWSTR(chunk.as_ptr()),
            chunk.len() as u32,
            None,
        );
        left += measure(hdc, remaining[..end].iter().map(|(ch, _)| *ch));
        remaining = &remaining[end..];
    }
}
