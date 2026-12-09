//! Pure Direct2D + DirectWrite + WIC offscreen renderer pushing premultiplied BGRA pixels to Win32 `UpdateLayeredWindow`.

use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_POINT_2F, D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1CreateFactory, ID2D1Brush, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP,
    HDC, ReleaseDC, SelectObject,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{HSTRING, Interface, PCWSTR};

use crate::model::{
    AgentHost, HitAction, HitRegion, IslandState, SettingsTab, TextFieldKind, agent_color_argb,
    agent_label, card_title, elapsed_label, fit_chars, jump_target, short_cwd, status_dot_argb,
};

pub const MARGIN_X: f32 = 12.0;
pub const MARGIN_TOP: f32 = 8.0;
pub const MARGIN_BOTTOM: f32 = 16.0;
pub const EXPANDED_W: f32 = 460.0;
pub const MAX_PANEL_H: f32 = 580.0;
/// The Terminals | Apps switch above the agent cards, including the gap below it.
const HOST_TABS_H: f32 = 34.0;
/// The note shown when the selected tab has no sessions.
const EMPTY_TAB_H: f32 = 44.0;

#[derive(Clone, Copy)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }

    fn to_rounded(self, r: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.to_d2d(),
            radiusX: r,
            radiusY: r,
        }
    }
}

fn color(argb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((argb >> 16) & 0xFF) as f32 / 255.0,
        g: ((argb >> 8) & 0xFF) as f32 / 255.0,
        b: (argb & 0xFF) as f32 / 255.0,
        a: ((argb >> 24) & 0xFF) as f32 / 255.0,
    }
}

fn color_alpha(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}

fn wide_units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub struct D2dRenderer {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    wic: IWICImagingFactory,
    fmt_title: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_body_bold: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_mono: IDWriteTextFormat,
    fmt_center_bold: IDWriteTextFormat,
    fmt_center_small: IDWriteTextFormat,
    dib_w: i32,
    dib_h: i32,
    mem_dc: HDC,
    dib_bmp: HBITMAP,
    dib_bits: *mut c_void,
    wic_bmp: Option<IWICBitmap>,
    rt: Option<ID2D1RenderTarget>,
    last_dpi: f32,
}

impl D2dRenderer {
    pub fn new() -> Result<Self, String> {
        // SAFETY: Factories live on UI thread after `CoInitializeEx(COINIT_APARTMENTTHREADED)`.
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                .map_err(|e| format!("D2D1CreateFactory: {e}"))?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory: {e}"))?;
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("WICImagingFactory: {e}"))?;

            let mk_fmt =
                |family: &str,
                 weight,
                 size: f32,
                 align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
                 valign: windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT|
                 -> Result<IDWriteTextFormat, String> {
                    let fam = HSTRING::from(family);
                    let loc = HSTRING::from("en-US");
                    let f = dwrite
                        .CreateTextFormat(
                            &fam,
                            None,
                            weight,
                            DWRITE_FONT_STYLE_NORMAL,
                            DWRITE_FONT_STRETCH_NORMAL,
                            size,
                            &loc,
                        )
                        .map_err(|e| format!("CreateTextFormat: {e}"))?;
                    let _ = f.SetTextAlignment(align);
                    let _ = f.SetParagraphAlignment(valign);
                    let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
                    Ok(f)
                };

            let fmt_title = mk_fmt(
                "Segoe UI",
                DWRITE_FONT_WEIGHT_BOLD,
                11.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_body = mk_fmt(
                "Segoe UI",
                DWRITE_FONT_WEIGHT_NORMAL,
                12.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            )?;
            let fmt_body_bold = mk_fmt(
                "Segoe UI",
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                12.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            )?;
            let fmt_small = mk_fmt(
                "Segoe UI",
                DWRITE_FONT_WEIGHT_MEDIUM,
                10.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            )?;
            let fmt_mono = mk_fmt(
                "Consolas",
                DWRITE_FONT_WEIGHT_NORMAL,
                11.0,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            )?;
            let fmt_center_bold = mk_fmt(
                "Segoe UI",
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                11.0,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_center_small = mk_fmt(
                "Segoe UI",
                DWRITE_FONT_WEIGHT_MEDIUM,
                10.0,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;

            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            ReleaseDC(None, screen_dc);

            Ok(Self {
                d2d,
                dwrite,
                wic,
                fmt_title,
                fmt_body,
                fmt_body_bold,
                fmt_small,
                fmt_mono,
                fmt_center_bold,
                fmt_center_small,
                dib_w: 0,
                dib_h: 0,
                mem_dc,
                dib_bmp: HBITMAP::default(),
                dib_bits: std::ptr::null_mut(),
                wic_bmp: None,
                rt: None,
                last_dpi: 1.0,
            })
        }
    }

    fn ensure_surface(&mut self, phys_w: i32, phys_h: i32, dpi_scale: f32) -> Result<(), String> {
        let w = phys_w.max(16);
        let h = phys_h.max(16);
        if self.dib_w == w
            && self.dib_h == h
            && (self.last_dpi - dpi_scale).abs() < 0.01
            && self.rt.is_some()
        {
            return Ok(());
        }
        // SAFETY: Destroys previous GDI DIB before allocating the resized DIB + WIC/D2D targets.
        unsafe {
            if !self.dib_bmp.is_invalid() {
                let _ = DeleteObject(self.dib_bmp.into());
                self.dib_bmp = HBITMAP::default();
                self.dib_bits = std::ptr::null_mut();
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let hbm = CreateDIBSection(Some(self.mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("CreateDIBSection: {e}"))?;
            SelectObject(self.mem_dc, hbm.into());
            self.dib_bmp = hbm;
            self.dib_bits = bits;

            let wic_bmp = self
                .wic
                .CreateBitmap(
                    w as u32,
                    h as u32,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnLoad,
                )
                .map_err(|e| format!("WIC CreateBitmap: {e}"))?;

            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0 * dpi_scale,
                dpiY: 96.0 * dpi_scale,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: Default::default(),
            };
            let rt = self
                .d2d
                .CreateWicBitmapRenderTarget(&wic_bmp, &rt_props)
                .map_err(|e| format!("CreateWicBitmapRenderTarget: {e}"))?;
            self.wic_bmp = Some(wic_bmp);
            self.rt = Some(rt);
            self.dib_w = w;
            self.dib_h = h;
            self.last_dpi = dpi_scale;
        }
        Ok(())
    }

    fn measure_height(&self, text: &str, fmt: &IDWriteTextFormat, max_w: f32) -> f32 {
        if text.is_empty() {
            return 16.0;
        }
        let u = wide_units(text);
        // SAFETY: DirectWrite layout read-only measurement on UI thread.
        unsafe {
            let Ok(layout) = self
                .dwrite
                .CreateTextLayout(&u, fmt, max_w.max(20.0), 2000.0)
            else {
                return 18.0;
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_ok() {
                metrics.height.max(14.0)
            } else {
                18.0
            }
        }
    }

    fn brush(
        &self,
        rt: &ID2D1RenderTarget,
        c: D2D1_COLOR_F,
    ) -> Result<ID2D1SolidColorBrush, String> {
        // SAFETY: `rt` is open inside `BeginDraw`/`EndDraw`.
        unsafe {
            rt.CreateSolidColorBrush(&c, None)
                .map_err(|e| format!("CreateSolidColorBrush: {e}"))
        }
    }

    fn draw_text(
        &self,
        rt: &ID2D1RenderTarget,
        text: &str,
        fmt: &IDWriteTextFormat,
        rect: RectF,
        argb: u32,
    ) {
        if text.is_empty() {
            return;
        }
        let Ok(br) = self.brush(rt, color(argb)) else {
            return;
        };
        let u = wide_units(text);
        let d2d_rect = rect.to_d2d();
        // SAFETY: `u` stays valid for synchronous Direct2D draw call.
        unsafe {
            rt.DrawText(
                &u,
                fmt,
                &d2d_rect,
                &br,
                Default::default(),
                Default::default(),
            );
        }
    }

    fn fill_round(&self, rt: &ID2D1RenderTarget, rect: RectF, r: f32, c: D2D1_COLOR_F) {
        let Ok(br) = self.brush(rt, c) else {
            return;
        };
        let rr = rect.to_rounded(r);
        // SAFETY: Valid RT & brush inside frame.
        unsafe { rt.FillRoundedRectangle(&rr, &br) };
    }

    fn stroke_round(&self, rt: &ID2D1RenderTarget, rect: RectF, r: f32, c: D2D1_COLOR_F, w: f32) {
        let Ok(br) = self.brush(rt, c) else {
            return;
        };
        let rr = rect.to_rounded(r);
        // SAFETY: Valid RT & brush inside frame.
        unsafe { rt.DrawRoundedRectangle(&rr, &br, w, None) };
    }

    fn draw_glow_dot(
        &self,
        rt: &ID2D1RenderTarget,
        cx: f32,
        cy: f32,
        dot_r: f32,
        rgb: u32,
        glow_alpha: f32,
    ) {
        if glow_alpha > 0.01 {
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: color_alpha(rgb, glow_alpha),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color_alpha(rgb, 0.0),
                },
            ];
            // SAFETY: Valid RT gradient creation within `BeginDraw`.
            if let Ok(sc) = unsafe {
                rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            } {
                let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: cx, y: cy },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: dot_r * 2.8,
                    radiusY: dot_r * 2.8,
                };
                if let Ok(rad) = unsafe { rt.CreateRadialGradientBrush(&props, None, &sc) } {
                    let g_ell = D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: dot_r * 2.8,
                        radiusY: dot_r * 2.8,
                    };
                    let brush_ref: ID2D1Brush = rad.cast().expect("radial cast");
                    unsafe { rt.FillEllipse(&g_ell, &brush_ref) };
                }
            }
        }
        if let Ok(br) = self.brush(rt, color_alpha(rgb, 1.0)) {
            let ell = D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: dot_r,
                radiusY: dot_r,
            };
            // SAFETY: Valid RT ellipse fill.
            unsafe { rt.FillEllipse(&ell, &br) };
        }
    }

    fn compute_expanded_content_height(&self, state: &IslandState) -> f32 {
        let mut h = 44.0;
        if state.status_banner.is_some() {
            h += 30.0;
        }
        if state.show_settings {
            h += 36.0;
            h += match state.active_tab {
                SettingsTab::Agents => {
                    let rows = state.hooks.hosts.len().div_ceil(3).max(1);
                    44.0 + (rows as f32) * 26.0 + 16.0
                }
                SettingsTab::Usage => 18.0 + (state.usage.len().max(1) as f32) * 62.0,
                SettingsTab::Ssh => 86.0 + (state.remotes.len() as f32) * 34.0,
                SettingsTab::Sound => 150.0,
            };
            return h + 14.0;
        }

        if state.sessions.is_empty() {
            return h + 116.0;
        }

        h += HOST_TABS_H;
        let visible = state.visible_sessions();
        if visible.is_empty() {
            return h + EMPTY_TAB_H + 10.0;
        }
        let card_inner_w = EXPANDED_W - 28.0 - 24.0;
        for s in visible {
            let mut ch = 58.0;
            if let Some(ref perm) = s.pending_permission {
                let desc_h = if perm.description.is_empty() {
                    0.0
                } else {
                    self.measure_height(&perm.description, &self.fmt_mono, card_inner_w - 20.0)
                        .min(64.0)
                };
                ch += 78.0 + desc_h;
            } else if let Some(ref plan) = s.pending_plan {
                let body_h = self
                    .measure_height(&plan.markdown, &self.fmt_small, card_inner_w - 20.0)
                    .clamp(36.0, 120.0);
                ch += 108.0 + body_h;
            } else if s.pending_question.is_some()
                || state.composer_open_for.get(&s.id).copied().unwrap_or(false)
            {
                let q = s
                    .pending_question
                    .as_deref()
                    .unwrap_or("Optional message to agent terminal");
                let qh = self
                    .measure_height(q, &self.fmt_small, card_inner_w - 20.0)
                    .clamp(22.0, 56.0);
                ch += 74.0 + qh;
            }
            h += ch + 8.0;
        }
        h + 10.0
    }

    pub fn update_targets(&self, state: &mut IslandState) {
        if state.is_expanded {
            let content_h = self.compute_expanded_content_height(state);
            state.target_w = EXPANDED_W;
            state.target_h = content_h.clamp(120.0, MAX_PANEL_H);
            state.max_scroll_y = (content_h - state.target_h).max(0.0);
            state.scroll_y = state.scroll_y.clamp(0.0, state.max_scroll_y);
        } else {
            state.target_w = state.collapsed_target_width();
            state.target_h = 38.0;
            state.scroll_y = 0.0;
            state.max_scroll_y = 0.0;
        }
    }

    pub fn render_to_wic(
        &mut self,
        state: &mut IslandState,
        dpi_scale: f32,
    ) -> Result<(i32, i32), String> {
        self.update_targets(state);
        state.hit_regions.clear();

        let dip_w = state.current_w + MARGIN_X * 2.0;
        let dip_h = state.current_h + MARGIN_TOP + MARGIN_BOTTOM;
        let phys_w = (dip_w * dpi_scale).round() as i32;
        let phys_h = (dip_h * dpi_scale).round() as i32;
        self.ensure_surface(phys_w, phys_h, dpi_scale)?;

        let rt = self.rt.as_ref().expect("render target").clone();
        // SAFETY: `rt` was created strictly for this thread and surface dimensions match `wic_bmp`.
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }

        let island = RectF {
            x: MARGIN_X,
            y: MARGIN_TOP,
            w: state.current_w,
            h: state.current_h,
        };
        let radius = if state.is_expanded { 20.0 } else { 19.0 };

        // Soft layered obsidian shadow (alpha fades outside pill cleanly)
        for (expand, a) in [(6.0, 0.14), (4.0, 0.22), (2.0, 0.34)] {
            self.fill_round(
                &rt,
                RectF {
                    x: island.x - expand,
                    y: island.y - expand * 0.4 + 3.0,
                    w: island.w + expand * 2.0,
                    h: island.h + expand * 2.0,
                },
                radius + expand,
                color_alpha(0x000000, a),
            );
        }

        // Main obsidian background + border
        let border_rgb = if !state.is_expanded && state.has_any_pending() {
            let p = (state.pulse_phase.sin() * 0.5 + 0.5).clamp(0.25, 0.75);
            color_alpha(0xFBBF24, p)
        } else if !state.is_expanded && state.done_flash_ticks > 0 {
            color_alpha(0x4ADE80, (state.done_flash_ticks as f32 / 90.0) * 0.75)
        } else {
            color_alpha(0xFFFFFF, 0.09)
        };
        self.fill_round(&rt, island, radius, color_alpha(0x0A0A0A, 0.96));
        self.stroke_round(&rt, island, radius, border_rgb, 1.0);

        if !state.is_expanded || state.current_w < EXPANDED_W * 0.78 {
            self.render_collapsed(&rt, state, island);
        } else {
            self.render_expanded(&rt, state, island);
        }

        // SAFETY: Matches `BeginDraw` above cleanly.
        let end_res = unsafe { rt.EndDraw(None, None) };
        if let Err(e) = end_res {
            return Err(format!("EndDraw: {e}"));
        }

        if let Some(ref wic_bmp) = self.wic_bmp {
            let stride = (phys_w as u32) * 4;
            let total = (stride * phys_h as u32) as usize;
            // SAFETY: `self.dib_bits` was allocated by `CreateDIBSection` with exact `phys_w * phys_h * 4` bytes.
            unsafe {
                let slice = std::slice::from_raw_parts_mut(self.dib_bits as *mut u8, total);
                wic_bmp
                    .CopyPixels(std::ptr::null(), stride, slice)
                    .map_err(|e| format!("CopyPixels: {e}"))?;
            }
        }
        Ok((phys_w, phys_h))
    }

    pub fn render_and_present(
        &mut self,
        hwnd: HWND,
        state: &mut IslandState,
        win_x: i32,
        win_y: i32,
        dpi_scale: f32,
    ) -> Result<(i32, i32), String> {
        let (phys_w, phys_h) = self.render_to_wic(state, dpi_scale)?;
        // SAFETY: `self.mem_dc` selects valid DIB sized `(phys_w, phys_h)` for `UpdateLayeredWindow`.
        unsafe {
            let pt_dst = POINT { x: win_x, y: win_y };
            let sz = SIZE {
                cx: phys_w,
                cy: phys_h,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let screen_dc = GetDC(None);
            let _ = UpdateLayeredWindow(
                hwnd,
                Some(screen_dc),
                Some(&pt_dst),
                Some(&sz),
                Some(self.mem_dc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            ReleaseDC(None, screen_dc);
        }

        Ok((phys_w, phys_h))
    }

    fn render_collapsed(&self, rt: &ID2D1RenderTarget, state: &mut IslandState, island: RectF) {
        let (summary, text_argb, dot_argb) = state.collapsed_summary();
        let pulse = 0.25 + 0.30 * (state.pulse_phase.sin() * 0.5 + 0.5);
        let glow_alpha = if state.has_any_pending() || state.working_count() > 0 {
            pulse
        } else if state.active_count() > 0 {
            0.28
        } else {
            0.0
        };
        self.draw_glow_dot(
            rt,
            island.x + 20.0,
            island.y + island.h * 0.5,
            4.2,
            dot_argb & 0x00FF_FFFF,
            glow_alpha,
        );

        let att = state.attention_count();
        let mini_dots = state.sessions.len().min(6);
        let right_pad = 14.0 + (mini_dots as f32) * 9.0 + if att > 0 { 22.0 } else { 0.0 };
        self.draw_text(
            rt,
            &summary,
            &self.fmt_body_bold,
            RectF {
                x: island.x + 32.0,
                y: island.y + 10.0,
                w: (island.w - 32.0 - right_pad).max(40.0),
                h: 22.0,
            },
            text_argb,
        );

        let mut dx = island.x + island.w - 16.0;
        if att > 0 {
            dx -= 18.0;
            self.fill_round(
                rt,
                RectF {
                    x: dx,
                    y: island.y + 11.0,
                    w: 18.0,
                    h: 16.0,
                },
                8.0,
                color(0xFFFB_BF24),
            );
            self.draw_text(
                rt,
                &att.to_string(),
                &self.fmt_center_bold,
                RectF {
                    x: dx,
                    y: island.y + 11.0,
                    w: 18.0,
                    h: 16.0,
                },
                0xFF0A_0A0A,
            );
            dx -= 6.0;
        }
        for s in state.sessions.iter().take(6).rev() {
            dx -= 9.0;
            self.draw_glow_dot(
                rt,
                dx + 3.0,
                island.y + island.h * 0.5,
                2.5,
                status_dot_argb(&s.status) & 0x00FF_FFFF,
                0.0,
            );
        }

        state.hit_regions.push(HitRegion {
            x: island.x,
            y: island.y,
            w: island.w,
            h: island.h,
            action: HitAction::ExpandIsland,
            is_no_drag: false,
        });
    }

    fn render_expanded(&self, rt: &ID2D1RenderTarget, state: &mut IslandState, island: RectF) {
        // Clip inside obsidian shell
        let clip_rect = island.to_d2d();
        // SAFETY: Matching `PopAxisAlignedClip` at end of function.
        unsafe { rt.PushAxisAlignedClip(&clip_rect, Default::default()) };

        // Header row (draggable background + Settings & Collapse buttons)
        self.draw_glow_dot(
            rt,
            island.x + 20.0,
            island.y + 20.0,
            4.0,
            if state.settings.bind_error.is_some() {
                0xFBBF24
            } else {
                0x94A3B8
            },
            0.28,
        );
        self.draw_text(
            rt,
            "WINSUR",
            &self.fmt_title,
            RectF {
                x: island.x + 31.0,
                y: island.y + 9.0,
                w: 84.0,
                h: 22.0,
            },
            0xFFF4_F4F5,
        );

        // Server port pill (`BUG-2` surfaced cleanly!)
        let port_rect = RectF {
            x: island.x + 104.0,
            y: island.y + 11.0,
            w: if state.settings.bind_error.is_some() {
                122.0
            } else {
                72.0
            },
            h: 18.0,
        };
        if state.settings.bind_error.is_some() {
            self.fill_round(rt, port_rect, 6.0, color_alpha(0xFBBF24, 0.16));
            self.stroke_round(rt, port_rect, 6.0, color_alpha(0xFBBF24, 0.45), 1.0);
            self.draw_text(
                rt,
                &format!(":{} busy · Retry", state.settings.http_port),
                &self.fmt_center_small,
                port_rect,
                0xFFFB_BF24,
            );
            state.hit_regions.push(HitRegion {
                x: port_rect.x,
                y: port_rect.y,
                w: port_rect.w,
                h: port_rect.h,
                action: HitAction::RetryServerBind,
                is_no_drag: true,
            });
        } else {
            self.fill_round(rt, port_rect, 6.0, color_alpha(0x4ADE80, 0.10));
            self.draw_text(
                rt,
                &format!(":{} live", state.settings.http_port),
                &self.fmt_center_small,
                port_rect,
                0xFF4A_DE80,
            );
        }

        let gear_rect = RectF {
            x: island.x + island.w - 76.0,
            y: island.y + 9.0,
            w: 32.0,
            h: 22.0,
        };
        let col_rect = RectF {
            x: island.x + island.w - 40.0,
            y: island.y + 9.0,
            w: 28.0,
            h: 22.0,
        };
        self.button(
            rt,
            state,
            gear_rect,
            "⚙",
            (state.show_settings, 0xFFA1_A1AA),
            HitAction::ToggleSettings,
        );
        self.button(
            rt,
            state,
            col_rect,
            "▲",
            (false, 0xFFA1_A1AA),
            HitAction::CollapseIsland,
        );

        let body_clip = RectF {
            x: island.x + 8.0,
            y: island.y + 38.0,
            w: island.w - 16.0,
            h: (island.h - 46.0).max(20.0),
        }
        .to_d2d();
        unsafe { rt.PushAxisAlignedClip(&body_clip, Default::default()) };

        let mut y = island.y + 42.0 - state.scroll_y;
        let left_x = island.x + 14.0;
        let inner_w = island.w - 28.0;

        if let Some((ref banner, is_err)) = state.status_banner.clone() {
            let br = RectF {
                x: left_x,
                y,
                w: inner_w,
                h: 22.0,
            };
            self.fill_round(
                rt,
                br,
                6.0,
                color_alpha(if is_err { 0xF87171 } else { 0x4ADE80 }, 0.14),
            );
            self.draw_text(
                rt,
                banner,
                &self.fmt_small,
                RectF {
                    x: br.x + 8.0,
                    y: br.y + 4.0,
                    w: br.w - 16.0,
                    h: 16.0,
                },
                if is_err { 0xFFF8_7171 } else { 0xFF86_EFAC },
            );
            y += 28.0;
        }

        if state.show_settings {
            self.render_settings(rt, state, left_x, inner_w, y);
        } else if state.sessions.is_empty() {
            self.render_empty_body(rt, state, left_x, inner_w, y);
        } else {
            self.render_host_tabs(rt, state, left_x, inner_w, y);
            y += HOST_TABS_H;
            let sessions: Vec<agent::port::session::AgentSession> =
                state.visible_sessions().into_iter().cloned().collect();
            if sessions.is_empty() {
                self.render_empty_tab(rt, state.host_tab, left_x, inner_w, y);
            }
            for s in &sessions {
                let card_h = self.render_agent_card(rt, state, s, left_x, inner_w, y);
                y += card_h + 8.0;
            }
        }

        // Scroll thumb indicator when overflowed
        if state.max_scroll_y > 1.0 {
            let track_h = (island.h - 56.0).max(20.0);
            let ratio = state.scroll_y / state.max_scroll_y;
            let thumb_h = (track_h * 0.25).clamp(24.0, track_h * 0.6);
            let thumb_y = island.y + 42.0 + ratio * (track_h - thumb_h);
            self.fill_round(
                rt,
                RectF {
                    x: island.x + island.w - 6.0,
                    y: thumb_y,
                    w: 3.0,
                    h: thumb_h,
                },
                1.5,
                color_alpha(0xFFFFFF, 0.22),
            );
        }

        unsafe {
            rt.PopAxisAlignedClip();
            rt.PopAxisAlignedClip();
        }
    }

    /// Terminals | Apps switch. A yellow dot marks a tab with an agent waiting on you.
    fn render_host_tabs(
        &self,
        rt: &ID2D1RenderTarget,
        state: &mut IslandState,
        x: f32,
        w: f32,
        y: f32,
    ) {
        let (terminals, apps) = state.host_counts();
        let tab_w = (w - 6.0) / 2.0;
        let tabs = [
            (AgentHost::Terminal, format!("Terminals  {terminals}")),
            (AgentHost::App, format!("Apps  {apps}")),
        ];
        for (i, (host, label)) in tabs.iter().enumerate() {
            let rect = RectF {
                x: x + (i as f32) * (tab_w + 6.0),
                y,
                w: tab_w,
                h: 26.0,
            };
            let active = state.host_tab == *host;
            self.button(
                rt,
                state,
                rect,
                label,
                (active, if active { 0xFFF4_F4F5 } else { 0xFF71_717A }),
                HitAction::SelectHost(*host),
            );
            if state.host_has_pending(*host) {
                self.draw_glow_dot(
                    rt,
                    rect.x + rect.w - 14.0,
                    rect.y + rect.h / 2.0,
                    3.2,
                    0xFBBF24,
                    0.35,
                );
            }
        }
    }

    fn render_empty_tab(&self, rt: &ID2D1RenderTarget, host: AgentHost, x: f32, w: f32, y: f32) {
        let card = RectF {
            x,
            y,
            w,
            h: EMPTY_TAB_H,
        };
        self.fill_round(rt, card, 12.0, color(0xFF14_1414));
        self.stroke_round(rt, card, 12.0, color_alpha(0xFFFFFF, 0.07), 1.0);
        let text = match host {
            AgentHost::Terminal => "No terminal agents running right now",
            AgentHost::App => "No agents running inside apps right now",
        };
        self.draw_text(
            rt,
            text,
            &self.fmt_small,
            RectF {
                x: x + 14.0,
                y: y + 15.0,
                w: w - 28.0,
                h: 16.0,
            },
            0xFF71_717A,
        );
    }

    fn render_empty_body(
        &self,
        rt: &ID2D1RenderTarget,
        state: &mut IslandState,
        x: f32,
        w: f32,
        y: f32,
    ) {
        let card = RectF { x, y, w, h: 102.0 };
        self.fill_round(rt, card, 14.0, color(0xFF14_1414));
        self.stroke_round(rt, card, 14.0, color_alpha(0xFFFFFF, 0.09), 1.0);

        self.draw_text(
            rt,
            "No active agent sessions yet",
            &self.fmt_body_bold,
            RectF {
                x: x + 14.0,
                y: y + 12.0,
                w: w - 28.0,
                h: 20.0,
            },
            0xFFF4_F4F5,
        );
        self.draw_text(
            rt,
            &format!(
                "{}/{} hooks connected ({} detected) · Listening on 127.0.0.1:{}",
                state.hooks.installed,
                state.hooks.hosts.len().max(state.hooks.total),
                state.hooks.detected,
                state.settings.http_port
            ),
            &self.fmt_small,
            RectF {
                x: x + 14.0,
                y: y + 34.0,
                w: w - 28.0,
                h: 18.0,
            },
            0xFFA1_A1AA,
        );

        let b1 = RectF {
            x: x + 14.0,
            y: y + 62.0,
            w: (w - 36.0) * 0.5,
            h: 28.0,
        };
        let b2 = RectF {
            x: b1.x + b1.w + 8.0,
            y: y + 62.0,
            w: (w - 36.0) * 0.5,
            h: 28.0,
        };
        self.primary_button(
            rt,
            state,
            b1,
            "Install Native Hooks",
            HitAction::InstallHooks { native_rust: true },
        );
        self.button(
            rt,
            state,
            b2,
            "Open Settings ⚙",
            (false, 0xFFA1_A1AA),
            HitAction::ToggleSettings,
        );
    }

    fn render_agent_card(
        &self,
        rt: &ID2D1RenderTarget,
        state: &mut IslandState,
        s: &agent::port::session::AgentSession,
        x: f32,
        w: f32,
        y: f32,
    ) -> f32 {
        let has_perm = s.pending_permission.is_some();
        let has_plan = s.pending_plan.is_some();
        let composer_open = state.composer_open_for.get(&s.id).copied().unwrap_or(false);
        let show_reply = (s.pending_question.is_some() || composer_open) && !has_plan;

        let inner_w = w - 24.0;
        let mut h = 58.0;

        let perm_desc_h = s.pending_permission.as_ref().map_or(0.0, |p| {
            if p.description.is_empty() {
                0.0
            } else {
                self.measure_height(&p.description, &self.fmt_mono, inner_w - 20.0)
                    .clamp(16.0, 64.0)
            }
        });
        if has_perm {
            h += 78.0 + perm_desc_h;
        }

        let plan_body_h = s.pending_plan.as_ref().map_or(0.0, |pl| {
            self.measure_height(&pl.markdown, &self.fmt_small, inner_w - 20.0)
                .clamp(36.0, 120.0)
        });
        if has_plan {
            h += 108.0 + plan_body_h;
        }

        let q_text = s
            .pending_question
            .as_deref()
            .unwrap_or("Optional message to agent terminal");
        let q_h = if show_reply {
            self.measure_height(q_text, &self.fmt_small, inner_w - 20.0)
                .clamp(20.0, 56.0)
        } else {
            0.0
        };
        if show_reply {
            h += 74.0 + q_h;
        }

        let card_rect = RectF { x, y, w, h };
        let (card_bg, card_border) = if has_perm {
            (color_alpha(0xFBBF24, 0.06), color_alpha(0xFBBF24, 0.34))
        } else if has_plan || s.pending_question.is_some() {
            (color_alpha(0x94A3B8, 0.06), color_alpha(0x94A3B8, 0.28))
        } else {
            (color(0xFF14_1414), color_alpha(0xFFFFFF, 0.10))
        };
        self.fill_round(rt, card_rect, 14.0, card_bg);
        self.stroke_round(rt, card_rect, 14.0, card_border, 1.0);

        if !has_perm && !has_plan && !show_reply {
            state.hit_regions.push(HitRegion {
                x,
                y,
                w,
                h,
                action: HitAction::FocusTerminal(s.id.clone()),
                is_no_drag: true,
            });
        }

        let accent = agent_color_argb(&s.agent_type);
        let label = agent_label(&s.agent_type);
        let initials: String = label
            .split_whitespace()
            .filter_map(|p| p.chars().next())
            .take(2)
            .collect();

        // Left avatar pill
        let av = RectF {
            x: x + 12.0,
            y: y + 11.0,
            w: 30.0,
            h: 30.0,
        };
        self.fill_round(rt, av, 9.0, color_alpha(accent & 0x00FF_FFFF, 0.14));
        self.stroke_round(rt, av, 9.0, color_alpha(accent & 0x00FF_FFFF, 0.32), 1.0);
        self.draw_text(rt, &initials, &self.fmt_center_bold, av, accent);

        // Task (or folder) + status + cwd. The badge sits to the right of the title, so the
        // title is fitted to the room before it.
        let badge_w = ((label.len() as f32) * 6.5 + 14.0).clamp(48.0, 86.0);
        let title_w = (w - 30.0 - badge_w - 32.0) - 50.0 - 8.0;
        self.draw_text(
            rt,
            &fit_chars(&card_title(s), (title_w / 7.0) as usize),
            &self.fmt_body_bold,
            RectF {
                x: x + 50.0,
                y: y + 8.0,
                w: title_w,
                h: 18.0,
            },
            0xFFF4_F4F5,
        );

        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let (status_line, status_col) = if has_perm {
            ("Permission needed".to_string(), 0xFFFB_BF24)
        } else if has_plan {
            ("Plan review".to_string(), 0xFFA7_8BFA)
        } else if s.pending_question.is_some() {
            ("Needs your answer".to_string(), 0xFF94_A3B8)
        } else if s.status == "thinking" {
            (state.status_detail(s, now_ms), 0xFF94_A3B8)
        } else if s.status == "idle" {
            (
                format!(
                    "{} · click to show {}",
                    state.status_detail(s, now_ms),
                    jump_target(s)
                ),
                0xFF4A_DE80,
            )
        } else if s.status == "error" {
            ("Error".to_string(), 0xFFF8_7171)
        } else {
            ("Offline".to_string(), 0xFF52_525B)
        };
        self.draw_glow_dot(
            rt,
            x + 53.0,
            y + 30.0,
            2.6,
            status_dot_argb(&s.status) & 0x00FF_FFFF,
            0.0,
        );
        let status_w = w - badge_w - 128.0;
        self.draw_text(
            rt,
            &fit_chars(&status_line, (status_w / 5.4) as usize),
            &self.fmt_small,
            RectF {
                x: x + 60.0,
                y: y + 23.0,
                w: status_w,
                h: 16.0,
            },
            status_col,
        );
        if !s.cwd.is_empty() {
            self.draw_text(
                rt,
                &short_cwd(&s.cwd),
                &self.fmt_mono,
                RectF {
                    x: x + 50.0,
                    y: y + 38.0,
                    w: inner_w - 60.0,
                    h: 14.0,
                },
                0xFF52_525B,
            );
        }

        // Right controls: optional chat button + agent badge + elapsed + dismiss
        let dismiss_r = RectF {
            x: x + w - 30.0,
            y: y + 10.0,
            w: 20.0,
            h: 20.0,
        };
        self.button(
            rt,
            state,
            dismiss_r,
            "×",
            (false, 0xFF71_717A),
            HitAction::DismissAgent(s.id.clone()),
        );

        let badge_r = RectF {
            x: dismiss_r.x - badge_w - 32.0,
            y: y + 11.0,
            w: badge_w,
            h: 18.0,
        };
        self.fill_round(rt, badge_r, 6.0, color_alpha(accent & 0x00FF_FFFF, 0.14));
        self.draw_text(rt, label, &self.fmt_center_small, badge_r, accent);

        self.draw_text(
            rt,
            &elapsed_label(s.last_event_ms),
            &self.fmt_center_small,
            RectF {
                x: dismiss_r.x - 30.0,
                y: y + 11.0,
                w: 28.0,
                h: 18.0,
            },
            0xFF71_717A,
        );

        if !has_perm {
            let chat_r = RectF {
                x: badge_r.x - 26.0,
                y: y + 10.0,
                w: 22.0,
                h: 20.0,
            };
            self.button(
                rt,
                state,
                chat_r,
                "💬",
                (composer_open, 0xFFA1_A1AA),
                HitAction::ToggleComposer(s.id.clone()),
            );
        }

        let sub_y = y + 58.0;

        if let Some(ref perm) = s.pending_permission {
            self.draw_text(
                rt,
                "PERMISSION REQUEST",
                &self.fmt_small,
                RectF {
                    x: x + 12.0,
                    y: sub_y,
                    w: 180.0,
                    h: 15.0,
                },
                0xFFFB_923C,
            );
            let box_r = RectF {
                x: x + 12.0,
                y: sub_y + 18.0,
                w: inner_w,
                h: 24.0 + perm_desc_h,
            };
            self.fill_round(rt, box_r, 9.0, color(0xFF0C_0C0C));
            self.stroke_round(rt, box_r, 9.0, color_alpha(0xFFFFFF, 0.09), 1.0);
            self.draw_text(
                rt,
                &perm.tool_name,
                &self.fmt_mono,
                RectF {
                    x: box_r.x + 10.0,
                    y: box_r.y + 6.0,
                    w: box_r.w - 20.0,
                    h: 16.0,
                },
                0xFFFB_BF24,
            );
            if !perm.description.is_empty() {
                self.draw_text(
                    rt,
                    &perm.description,
                    &self.fmt_mono,
                    RectF {
                        x: box_r.x + 10.0,
                        y: box_r.y + 22.0,
                        w: box_r.w - 20.0,
                        h: perm_desc_h,
                    },
                    0xFFA1_A1AA,
                );
            }
            let btn_y = box_r.y + box_r.h + 8.0;
            let half = (inner_w - 8.0) * 0.5;
            self.button(
                rt,
                state,
                RectF {
                    x: x + 12.0,
                    y: btn_y,
                    w: half,
                    h: 28.0,
                },
                "Deny  [ESC]",
                (false, 0xFFA1_A1AA),
                HitAction::DenyPermission(s.id.clone()),
            );
            self.primary_button(
                rt,
                state,
                RectF {
                    x: x + 12.0 + half + 8.0,
                    y: btn_y,
                    w: half,
                    h: 28.0,
                },
                "Allow  [Enter]",
                HitAction::AllowPermission(s.id.clone()),
            );
        } else if let Some(ref plan) = s.pending_plan {
            self.draw_text(
                rt,
                &plan.title,
                &self.fmt_small,
                RectF {
                    x: x + 12.0,
                    y: sub_y,
                    w: inner_w - 30.0,
                    h: 16.0,
                },
                0xFFA7_8BFA,
            );
            self.button(
                rt,
                state,
                RectF {
                    x: x + w - 34.0,
                    y: sub_y - 2.0,
                    w: 22.0,
                    h: 18.0,
                },
                "×",
                (false, 0xFF71_717A),
                HitAction::DismissPlan(s.id.clone()),
            );
            let box_r = RectF {
                x: x + 12.0,
                y: sub_y + 19.0,
                w: inner_w,
                h: plan_body_h + 14.0,
            };
            self.fill_round(rt, box_r, 9.0, color(0xFF0C_0C0C));
            self.stroke_round(rt, box_r, 9.0, color_alpha(0xFFFFFF, 0.09), 1.0);
            self.draw_text(
                rt,
                &plan.markdown,
                &self.fmt_small,
                RectF {
                    x: box_r.x + 10.0,
                    y: box_r.y + 7.0,
                    w: box_r.w - 20.0,
                    h: plan_body_h,
                },
                0xFFA1_A1AA,
            );

            let input_r = RectF {
                x: x + 12.0,
                y: box_r.y + box_r.h + 8.0,
                w: inner_w,
                h: 28.0,
            };
            self.text_input_box(
                rt,
                state,
                input_r,
                TextFieldKind::PlanFeedback,
                &s.id,
                "Optional feedback before approve…",
            );
            let btn_y = input_r.y + 34.0;
            let half = (inner_w - 8.0) * 0.5;
            self.button(
                rt,
                state,
                RectF {
                    x: x + 12.0,
                    y: btn_y,
                    w: half,
                    h: 28.0,
                },
                "Feedback",
                (false, 0xFFA1_A1AA),
                HitAction::FeedbackPlan(s.id.clone()),
            );
            self.primary_button(
                rt,
                state,
                RectF {
                    x: x + 12.0 + half + 8.0,
                    y: btn_y,
                    w: half,
                    h: 28.0,
                },
                "Approve Plan",
                HitAction::ApprovePlan(s.id.clone()),
            );
        } else if show_reply {
            self.draw_text(
                rt,
                if s.pending_question.is_some() {
                    "AGENT NEEDS YOUR ANSWER"
                } else {
                    "OPTIONAL MESSAGE TO TERMINAL"
                },
                &self.fmt_small,
                RectF {
                    x: x + 12.0,
                    y: sub_y,
                    w: inner_w,
                    h: 16.0,
                },
                if s.pending_question.is_some() {
                    0xFF94_A3B8
                } else {
                    0xFF71_717A
                },
            );
            let q_box = RectF {
                x: x + 12.0,
                y: sub_y + 18.0,
                w: inner_w,
                h: q_h + 12.0,
            };
            self.fill_round(rt, q_box, 9.0, color(0xFF0C_0C0C));
            self.stroke_round(rt, q_box, 9.0, color_alpha(0xFFFFFF, 0.08), 1.0);
            self.draw_text(
                rt,
                q_text,
                &self.fmt_small,
                RectF {
                    x: q_box.x + 10.0,
                    y: q_box.y + 6.0,
                    w: q_box.w - 20.0,
                    h: q_h,
                },
                0xFFA1_A1AA,
            );
            let row_y = q_box.y + q_box.h + 8.0;
            let input_r = RectF {
                x: x + 12.0,
                y: row_y,
                w: inner_w - 68.0,
                h: 28.0,
            };
            let send_r = RectF {
                x: input_r.x + input_r.w + 6.0,
                y: row_y,
                w: 62.0,
                h: 28.0,
            };
            self.text_input_box(
                rt,
                state,
                input_r,
                TextFieldKind::AgentReply,
                &s.id,
                "Type message…",
            );
            self.primary_button(
                rt,
                state,
                send_r,
                "Send",
                HitAction::SendQuestion(s.id.clone()),
            );
        }

        h
    }

    fn render_settings(
        &self,
        rt: &ID2D1RenderTarget,
        state: &mut IslandState,
        x: f32,
        w: f32,
        mut y: f32,
    ) {
        let tabs = [
            (SettingsTab::Agents, "Agents"),
            (SettingsTab::Usage, "Usage"),
            (SettingsTab::Ssh, "SSH"),
            (SettingsTab::Sound, "Sound"),
        ];
        let tab_w = (w - 18.0) / 4.0;
        for (i, (tab, title)) in tabs.iter().enumerate() {
            let tr = RectF {
                x: x + (i as f32) * (tab_w + 6.0),
                y,
                w: tab_w,
                h: 26.0,
            };
            self.button(
                rt,
                state,
                tr,
                title,
                (
                    state.active_tab == *tab,
                    if state.active_tab == *tab {
                        0xFFF4_F4F5
                    } else {
                        0xFF71_717A
                    },
                ),
                HitAction::SelectTab(*tab),
            );
        }
        y += 34.0;

        match state.active_tab {
            SettingsTab::Agents => {
                let summary = format!(
                    "{}/{} hooked · {} detected",
                    state.hooks.installed,
                    state.hooks.hosts.len(),
                    state.hooks.detected
                );
                self.draw_text(
                    rt,
                    &summary,
                    &self.fmt_small,
                    RectF {
                        x,
                        y: y + 5.0,
                        w: 160.0,
                        h: 18.0,
                    },
                    0xFFA1_A1AA,
                );
                self.primary_button(
                    rt,
                    state,
                    RectF {
                        x: x + w - 210.0,
                        y,
                        w: 76.0,
                        h: 24.0,
                    },
                    "Native Hook",
                    HitAction::InstallHooks { native_rust: true },
                );
                self.button(
                    rt,
                    state,
                    RectF {
                        x: x + w - 128.0,
                        y,
                        w: 62.0,
                        h: 24.0,
                    },
                    "PS1 Hook",
                    (false, 0xFFA1_A1AA),
                    HitAction::InstallHooks { native_rust: false },
                );
                self.button(
                    rt,
                    state,
                    RectF {
                        x: x + w - 60.0,
                        y,
                        w: 60.0,
                        h: 24.0,
                    },
                    "Remove",
                    (false, 0xFFF8_7171),
                    HitAction::UninstallHooks,
                );
                y += 32.0;

                let col_w = (w - 12.0) / 3.0;
                for (idx, h) in state.hooks.hosts.iter().enumerate() {
                    let row = idx / 3;
                    let col = idx % 3;
                    let pr = RectF {
                        x: x + (col as f32) * (col_w + 6.0),
                        y: y + (row as f32) * 26.0,
                        w: col_w,
                        h: 21.0,
                    };
                    let col_rgb = if h.installed {
                        0x4ADE80
                    } else if h.detected {
                        0xFBBF24
                    } else {
                        0x52525B
                    };
                    self.fill_round(rt, pr, 5.0, color_alpha(col_rgb, 0.10));
                    self.stroke_round(rt, pr, 5.0, color_alpha(col_rgb, 0.28), 1.0);
                    self.draw_text(
                        rt,
                        &h.name,
                        &self.fmt_center_small,
                        pr,
                        0xFF00_0000 | col_rgb,
                    );
                }
            }
            SettingsTab::Usage => {
                if state.usage.is_empty() {
                    self.draw_text(
                        rt,
                        "No local usage stats found.",
                        &self.fmt_small,
                        RectF {
                            x,
                            y: y + 8.0,
                            w,
                            h: 20.0,
                        },
                        0xFF71_717A,
                    );
                }
                for u in &state.usage {
                    let ur = RectF { x, y, w, h: 54.0 };
                    self.fill_round(rt, ur, 9.0, color(0xFF14_1414));
                    self.stroke_round(rt, ur, 9.0, color_alpha(0xFFFFFF, 0.08), 1.0);
                    self.draw_text(
                        rt,
                        &u.label,
                        &self.fmt_body_bold,
                        RectF {
                            x: x + 10.0,
                            y: y + 6.0,
                            w: 220.0,
                            h: 16.0,
                        },
                        0xFFF4_F4F5,
                    );
                    let right_stat = match (u.remaining, u.limit) {
                        (Some(rem), Some(lim)) => format!("{rem:.0} / {lim:.0} left"),
                        _ if u.ok => "active".into(),
                        _ => "n/a".into(),
                    };
                    self.draw_text(
                        rt,
                        &right_stat,
                        &self.fmt_small,
                        RectF {
                            x: x + w - 130.0,
                            y: y + 8.0,
                            w: 120.0,
                            h: 16.0,
                        },
                        if u.ok { 0xFF4A_DE80 } else { 0xFF71_717A },
                    );
                    if let (Some(used), Some(lim)) = (u.used, u.limit)
                        && lim > 0.0
                    {
                        let bar = RectF {
                            x: x + 10.0,
                            y: y + 26.0,
                            w: w - 20.0,
                            h: 4.0,
                        };
                        self.fill_round(rt, bar, 2.0, color_alpha(0xFFFFFF, 0.07));
                        let pct = (used / lim).clamp(0.0, 1.0) as f32;
                        self.fill_round(
                            rt,
                            RectF {
                                x: bar.x,
                                y: bar.y,
                                w: (bar.w * pct).max(4.0),
                                h: 4.0,
                            },
                            2.0,
                            color(0xFF94_A3B8),
                        );
                    }
                    self.draw_text(
                        rt,
                        &u.detail,
                        &self.fmt_small,
                        RectF {
                            x: x + 10.0,
                            y: y + 34.0,
                            w: w - 20.0,
                            h: 15.0,
                        },
                        0xFF71_717A,
                    );
                    y += 60.0;
                }
            }
            SettingsTab::Ssh => {
                self.draw_text(
                    rt,
                    "Reverse tunnel remote hooks to local 18900:",
                    &self.fmt_small,
                    RectF { x, y, w, h: 16.0 },
                    0xFF71_717A,
                );
                y += 20.0;
                self.text_input_box(
                    rt,
                    state,
                    RectF {
                        x,
                        y,
                        w: 100.0,
                        h: 26.0,
                    },
                    TextFieldKind::SshName,
                    "",
                    "name",
                );
                self.text_input_box(
                    rt,
                    state,
                    RectF {
                        x: x + 106.0,
                        y,
                        w: w - 166.0,
                        h: 26.0,
                    },
                    TextFieldKind::SshHost,
                    "",
                    "user@host",
                );
                self.primary_button(
                    rt,
                    state,
                    RectF {
                        x: x + w - 54.0,
                        y,
                        w: 54.0,
                        h: 26.0,
                    },
                    "Add",
                    HitAction::AddSshRemote,
                );
                y += 34.0;
                let remotes = state.remotes.clone();
                for r in &remotes {
                    let rr = RectF { x, y, w, h: 28.0 };
                    self.fill_round(rt, rr, 7.0, color(0xFF14_1414));
                    self.draw_text(
                        rt,
                        &format!("{}  ({})", r.name, r.host),
                        &self.fmt_small,
                        RectF {
                            x: x + 10.0,
                            y: y + 7.0,
                            w: w - 70.0,
                            h: 16.0,
                        },
                        0xFFE4_E4E7,
                    );
                    self.button(
                        rt,
                        state,
                        RectF {
                            x: x + w - 58.0,
                            y: y + 3.0,
                            w: 54.0,
                            h: 22.0,
                        },
                        "Remove",
                        (false, 0xFFF8_7171),
                        HitAction::RemoveSshRemote(r.id.clone()),
                    );
                    y += 33.0;
                }
            }
            SettingsTab::Sound => {
                let s_label = if state.settings.sound_enabled {
                    "Sound Alerts: ON"
                } else {
                    "Sound Alerts: OFF"
                };
                self.button(
                    rt,
                    state,
                    RectF {
                        x,
                        y,
                        w: w * 0.5 - 4.0,
                        h: 28.0,
                    },
                    s_label,
                    (
                        state.settings.sound_enabled,
                        if state.settings.sound_enabled {
                            0xFF4A_DE80
                        } else {
                            0xFF71_717A
                        },
                    ),
                    HitAction::ToggleSound,
                );
                self.button(
                    rt,
                    state,
                    RectF {
                        x: x + w * 0.5 + 4.0,
                        y,
                        w: w * 0.5 - 4.0,
                        h: 28.0,
                    },
                    "Test Chime",
                    (false, 0xFFF4_F4F5),
                    HitAction::TestSound,
                );
                y += 38.0;
                self.draw_text(
                    rt,
                    &format!("Volume: {}%", state.settings.sound_volume),
                    &self.fmt_body,
                    RectF {
                        x,
                        y: y + 4.0,
                        w: 140.0,
                        h: 20.0,
                    },
                    0xFFA1_A1AA,
                );
                self.button(
                    rt,
                    state,
                    RectF {
                        x: x + 148.0,
                        y,
                        w: 44.0,
                        h: 26.0,
                    },
                    "-10%",
                    (false, 0xFFF4_F4F5),
                    HitAction::VolumeDelta(-10),
                );
                self.button(
                    rt,
                    state,
                    RectF {
                        x: x + 198.0,
                        y,
                        w: 44.0,
                        h: 26.0,
                    },
                    "+10%",
                    (false, 0xFFF4_F4F5),
                    HitAction::VolumeDelta(10),
                );
                y += 42.0;
                self.button(
                    rt,
                    state,
                    RectF { x, y, w, h: 28.0 },
                    "Clear All Active Agent Cards",
                    (false, 0xFFF8_7171),
                    HitAction::ClearAllSessions,
                );
            }
        }
    }

    fn text_input_box(
        &self,
        rt: &ID2D1RenderTarget,
        state: &mut IslandState,
        rect: RectF,
        kind: TextFieldKind,
        session_id: &str,
        placeholder: &str,
    ) {
        let focused = state
            .active_input
            .as_ref()
            .is_some_and(|i| i.kind == kind && i.session_id == session_id);
        let value = if focused {
            state
                .active_input
                .as_ref()
                .map(|i| i.text.clone())
                .unwrap_or_default()
        } else {
            match kind {
                TextFieldKind::SshName => state.ssh_name_buf.clone(),
                TextFieldKind::SshHost => state.ssh_host_buf.clone(),
                _ => String::new(),
            }
        };
        self.fill_round(rt, rect, 7.0, color(0xFF0C_0C0C));
        self.stroke_round(
            rt,
            rect,
            7.0,
            color_alpha(0xFFFFFF, if focused { 0.42 } else { 0.12 }),
            1.0,
        );
        let (shown, argb) = if !value.is_empty() {
            (
                if focused { format!("{value}|") } else { value },
                0xFFF4_F4F5,
            )
        } else if focused {
            ("|".into(), 0xFFF4_F4F5)
        } else {
            (placeholder.into(), 0xFF52_525B)
        };
        self.draw_text(
            rt,
            &shown,
            &self.fmt_small,
            RectF {
                x: rect.x + 8.0,
                y: rect.y + 6.0,
                w: rect.w - 16.0,
                h: rect.h - 10.0,
            },
            argb,
        );
        state.hit_regions.push(HitRegion {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            action: HitAction::FocusInput(kind, session_id.to_string()),
            is_no_drag: true,
        });
    }

    fn button(
        &self,
        rt: &ID2D1RenderTarget,
        state: &mut IslandState,
        rect: RectF,
        label: &str,
        style: (bool, u32),
        action: HitAction,
    ) {
        let (active, text_argb) = style;
        let hovered = state
            .hover_idx
            .is_some_and(|i| state.hit_regions.len() == i);
        let bg = if active {
            color_alpha(0xFFFFFF, 0.12)
        } else if hovered {
            color(0xFF1F_1F22)
        } else {
            color(0xFF16_1618)
        };
        self.fill_round(rt, rect, 7.0, bg);
        self.stroke_round(rt, rect, 7.0, color_alpha(0xFFFFFF, 0.10), 1.0);
        self.draw_text(rt, label, &self.fmt_center_bold, rect, text_argb);
        state.hit_regions.push(HitRegion {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            action,
            is_no_drag: true,
        });
    }

    fn primary_button(
        &self,
        rt: &ID2D1RenderTarget,
        state: &mut IslandState,
        rect: RectF,
        label: &str,
        action: HitAction,
    ) {
        self.fill_round(rt, rect, 7.0, color(0xFFF4_F4F5));
        self.draw_text(rt, label, &self.fmt_center_bold, rect, 0xFF0A_0A0A);
        state.hit_regions.push(HitRegion {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            action,
            is_no_drag: true,
        });
    }
}

impl Drop for D2dRenderer {
    fn drop(&mut self) {
        // SAFETY: Releases GDI bitmap & memory DC created in `new`/`ensure_surface`.
        unsafe {
            if !self.dib_bmp.is_invalid() {
                let _ = DeleteObject(self.dib_bmp.into());
            }
            if !self.mem_dc.is_invalid() {
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

pub fn load_hicon_from_ico_bytes(
    ico_bytes: Option<&[u8]>,
) -> Option<windows::Win32::UI::WindowsAndMessaging::HICON> {
    let bytes = ico_bytes?;
    if bytes.len() < 22 {
        return None;
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    if count == 0 || bytes.len() < 6 + count * 16 {
        return None;
    }
    // Prefer 32x32 or largest entry inside ICO directory
    let mut best_off = 0usize;
    let mut best_len = 0usize;
    let mut best_score = 0usize;
    for i in 0..count {
        let base = 6 + i * 16;
        let w = if bytes[base] == 0 {
            256
        } else {
            bytes[base] as usize
        };
        let size = u32::from_le_bytes([
            bytes[base + 8],
            bytes[base + 9],
            bytes[base + 10],
            bytes[base + 11],
        ]) as usize;
        let off = u32::from_le_bytes([
            bytes[base + 12],
            bytes[base + 13],
            bytes[base + 14],
            bytes[base + 15],
        ]) as usize;
        if off + size <= bytes.len() && (w == 32 || w >= best_score) {
            best_score = w;
            best_off = off;
            best_len = size;
            if w == 32 {
                break;
            }
        }
    }
    if best_len == 0 {
        return None;
    }
    // SAFETY: Valid slice inside static `.ico` bytes passed to `CreateIconFromResourceEx`.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::CreateIconFromResourceEx(
            &bytes[best_off..best_off + best_len],
            true,
            0x0003_0000,
            32,
            32,
            Default::default(),
        )
        .ok()
    }
}

pub fn desktop_work_area() -> RECT {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    // SAFETY: Read-only `SystemParametersInfoW(SPI_GETWORKAREA)`.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
            windows::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA,
            0,
            Some((&mut rc as *mut RECT).cast()),
            Default::default(),
        );
    }
    rc
}

pub fn clipboard_text() -> Option<String> {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    // SAFETY: Standard Win32 clipboard lock/unlock sequence reading NUL-terminated UTF-16.
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
            return None;
        }
        if OpenClipboard(None).is_err() {
            return None;
        }
        let res = (|| {
            let h = GetClipboardData(CF_UNICODETEXT).ok()?;
            let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(h.0));
            if ptr.is_null() {
                return None;
            }
            let pw = ptr as *const u16;
            let mut len = 0usize;
            while *pw.add(len) != 0 && len < 4096 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(pw, len));
            let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(h.0));
            Some(s)
        })();
        let _ = CloseClipboard();
        res
    }
}

pub fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn unused_pcwstr(v: &[u16]) -> PCWSTR {
    PCWSTR(v.as_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{HookHostItem, HookSummary, UiSettings};
    use agent::port::session::{AgentSession, PendingPermission};
    use serde_json::{Map, Value};

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    fn adler32(bytes: &[u8]) -> u32 {
        let (mut s1, mut s2): (u32, u32) = (1, 0);
        for &b in bytes {
            s1 = (s1 + u32::from(b)) % 65521;
            s2 = (s2 + s1) % 65521;
        }
        (s2 << 16) | s1
    }

    fn write_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let c = crc32(&out[start..]);
        out.extend_from_slice(&c.to_be_bytes());
    }

    fn encode_png_rgba(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
        let mut raw = Vec::with_capacity(h * (1 + w * 4));
        for y in 0..h {
            raw.push(0);
            raw.extend_from_slice(&rgba[y * w * 4..(y + 1) * w * 4]);
        }
        let mut z = vec![0x78u8, 0x01];
        for (idx, chunk) in raw.chunks(65535).enumerate() {
            let last = (idx + 1) * 65535 >= raw.len();
            z.push(u8::from(last));
            let len = chunk.len() as u16;
            z.extend_from_slice(&len.to_le_bytes());
            z.extend_from_slice(&(!len).to_le_bytes());
            z.extend_from_slice(chunk);
        }
        z.extend_from_slice(&adler32(&raw).to_be_bytes());

        let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&(w as u32).to_be_bytes());
        ihdr.extend_from_slice(&(h as u32).to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        write_chunk(&mut png, b"IHDR", &ihdr);
        write_chunk(&mut png, b"IDAT", &z);
        write_chunk(&mut png, b"IEND", &[]);
        png
    }

    fn save_backdrop_png(renderer: &D2dRenderer, w: i32, h: i32, path: &std::path::Path) {
        let uw = w as usize;
        let uh = h as usize;
        // SAFETY: `dib_bits` holds `w * h * 4` premultiplied BGRA bytes from `render_to_wic`.
        let pbgra =
            unsafe { std::slice::from_raw_parts(renderer.dib_bits as *const u8, uw * uh * 4) };
        let mut rgba = Vec::with_capacity(uw * uh * 4);
        // Composite over cool dark slate wallpaper (#262936) so glass border + drop shadow are clearly visible
        let (bg_r, bg_g, bg_b) = (0x26u16, 0x29u16, 0x36u16);
        for px in pbgra.chunks_exact(4) {
            let (b, g, r, a) = (
                u16::from(px[0]),
                u16::from(px[1]),
                u16::from(px[2]),
                u16::from(px[3]),
            );
            let inv = 255 - a;
            rgba.push(((r + (bg_r * inv) / 255).min(255)) as u8);
            rgba.push(((g + (bg_g * inv) / 255).min(255)) as u8);
            rgba.push(((b + (bg_b * inv) / 255).min(255)) as u8);
            rgba.push(255);
        }
        let png = encode_png_rgba(uw, uh, &rgba);
        if let Some(p) = path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        std::fs::write(path, png).expect("write preview png");
    }

    #[test]
    fn renders_collapsed_expanded_and_settings_pixels_cleanly() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let mut renderer = D2dRenderer::new().expect("d2d renderer");
        let mut st = IslandState::new(UiSettings::default());
        st.hooks = HookSummary {
            total: 27,
            detected: 4,
            installed: 3,
            native_mode: true,
            hosts: vec![
                HookHostItem {
                    key: "claude_code".into(),
                    name: "Claude".into(),
                    detected: true,
                    installed: true,
                },
                HookHostItem {
                    key: "codex".into(),
                    name: "Codex".into(),
                    detected: true,
                    installed: true,
                },
                HookHostItem {
                    key: "cursor".into(),
                    name: "Cursor".into(),
                    detected: true,
                    installed: false,
                },
            ],
            message: None,
        };

        // 1. Collapsed pill preview
        renderer.update_targets(&mut st);
        st.current_w = st.target_w;
        st.current_h = st.target_h;
        let (cw, ch) = renderer
            .render_to_wic(&mut st, 1.25)
            .expect("collapsed render");
        assert!(cw > 200 && ch > 40);
        let scratch = std::env::temp_dir().join("winsur-ui-preview");
        std::fs::create_dir_all(&scratch).expect("preview dir");
        save_backdrop_png(&renderer, cw, ch, &scratch.join("preview-collapsed.png"));

        // 2. Expanded live PermissionRequest + Codex working card
        let _ = st.apply_sessions(vec![
            AgentSession {
                id: "s-claude".into(),
                agent_type: "claude-code".into(),
                status: "waiting".into(),
                name: "winsur-rust".into(),
                cwd: "C:\\Users\\acer\\winsur-rust".into(),
                started_at: "2026-12-08T19:00:00Z".into(),
                last_event_at: "2026-12-08T19:00:00Z".into(),
                pending_permission: Some(PendingPermission {
                    tool_name: "Bash".into(),
                    tool_input: Value::Object(Map::new()),
                    description: "cargo clippy --all-targets -- -D warnings".into(),
                    timestamp: "2026-12-08T19:00:00Z".into(),
                }),
                pending_question: None,
                pending_plan: None,
                last_tool: Some("Bash".into()),
                remote_host: None,
                last_event_ms: i64::MAX / 2,
                last_seq: 1,
                title: Some("Rate limit the login endpoint".into()),
                waiting_tool: None,
                origin: None,
                named_title: None,
            },
            AgentSession {
                id: "s-codex".into(),
                agent_type: "codex".into(),
                status: "thinking".into(),
                name: "win-ui".into(),
                cwd: "C:\\Users\\acer\\winsur-rust\\rust\\win-ui".into(),
                started_at: "2026-12-08T19:00:00Z".into(),
                last_event_at: "2026-12-08T19:00:00Z".into(),
                pending_permission: None,
                pending_question: None,
                pending_plan: None,
                last_tool: Some("Edit".into()),
                remote_host: None,
                last_event_ms: i64::MAX / 2,
                last_seq: 2,
                title: None,
                waiting_tool: None,
                origin: None,
                named_title: None,
            },
        ]);
        renderer.update_targets(&mut st);
        st.current_w = st.target_w;
        st.current_h = st.target_h;
        let (ew, eh) = renderer
            .render_to_wic(&mut st, 1.25)
            .expect("expanded render");
        assert!(ew > 460 && eh > 250);
        save_backdrop_png(&renderer, ew, eh, &scratch.join("preview-expanded.png"));

        // 2b. Apps tab: a Cursor session that finished a few minutes ago
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let mut sessions = st.sessions.clone();
        sessions.push(AgentSession {
            id: "s-cursor".into(),
            agent_type: "cursor".into(),
            status: "idle".into(),
            name: "landing-page".into(),
            cwd: "C:\\code\\landing-page".into(),
            started_at: "2026-12-08T19:00:00Z".into(),
            last_event_at: "2026-12-08T19:00:00Z".into(),
            pending_permission: None,
            pending_question: None,
            pending_plan: None,
            last_tool: None,
            remote_host: None,
            last_event_ms: now_ms - 4 * 60_000,
            last_seq: 3,
            title: Some("Rebuild the hero section".into()),
            waiting_tool: None,
            origin: None,
            named_title: None,
        });
        let _ = st.apply_sessions(sessions);
        st.host_tab = AgentHost::App;
        renderer.update_targets(&mut st);
        st.current_w = st.target_w;
        st.current_h = st.target_h;
        let (aw, ah) = renderer.render_to_wic(&mut st, 1.25).expect("apps render");
        assert!(aw > 460 && ah > 120);
        save_backdrop_png(&renderer, aw, ah, &scratch.join("preview-apps.png"));
        st.host_tab = AgentHost::Terminal;

        // 3. Settings panel preview
        st.show_settings = true;
        renderer.update_targets(&mut st);
        st.current_w = st.target_w;
        st.current_h = st.target_h;
        let (sw, sh) = renderer
            .render_to_wic(&mut st, 1.25)
            .expect("settings render");
        assert!(sw > 460 && sh > 100);
        save_backdrop_png(&renderer, sw, sh, &scratch.join("preview-settings.png"));
    }
}
