//! Карта: подложка из тайлов, точки, маршрут, цель и игрок. Перетаскивание — сдвиг, колесо — масштаб
//! вокруг курсора, щелчок по точке — выбрать её целью.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use egui::{Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2, pos2, vec2};

use super::anim;
use super::markerstyle::{self, MarkerStyle};
use super::theme::{self, color};
use crate::glossary;
use crate::maplayout::MapLayout;
use crate::markers::Marker;
use crate::navigation::PlayerPose;

mod sigils;

/// Значок группы в списках и фильтрах; size — полная ширина в логических пикселях.
pub fn paint_badge(p: &egui::Painter, center: Pos2, size: f32, group: &str) {
    sigils::paint(p, center, size, group, None, 0., None);
}

/// Для карточки конкретной точки учитываем и подтип (посылка, магазин, праздничный сундук).
pub fn paint_task_badge(p: &egui::Painter, center: Pos2, size: f32, type_id: i64) {
    paint_badge(p, center, size, sigils::symbol(type_id, &glossary::group_of(type_id)));
}

/// Подложка грузится в половинном разрешении (3072×2048): чётко при обычном приближении и быстро.
const TEX_DIV: usize = 2;
/// Самая длинная сторона текстуры подложки (видеокарты держат не меньше 8192).
const MAX_TEX_SIDE: usize = 8192;
/// сколько ближайших остановок маршрута рисуем ярко и с номерами
pub const NEAR_STOPS: usize = 6;

struct Tiles {
    city: Option<(egui::ColorImage, MapLayout)>,
    floors: Vec<egui::ColorImage>,
}

pub struct MapView {
    pub center: Pos2, // ед. карты
    pub zoom: f32,    // пикселей экрана на ед. карты
    fitted: bool,
    last_target: Option<i64>,
    had_pose: bool,
    /// плавный перелёт к точке или масштабу; перетаскивание и колесо его прерывают
    fly: Option<Fly>,
    tex: Option<egui::TextureHandle>,
    loading: Option<Receiver<Tiles>>,
    pub shift: crate::sewer::Offset,
    floors: Vec<egui::TextureHandle>,
    /// Номер отображаемого этажа. 0 — город.
    pub level: u8,
    last_area: Vec2,
    manual: bool,
    /// сетка тайлов подложки: размер карты берётся из неё (карта растёт с обновлениями игры)
    layout: MapLayout,
    hover: Option<i64>,
    /// область с точками (ед. карты): её и вписываем при запуске, а не всю подложку с морем
    pub bounds: Option<Rect>,
    /// области поверх карты (плавающие кнопки): там точки не подсвечиваются и не выбираются
    pub reserved: Vec<Rect>,
}

/// Перелёт карты: откуда, куда и когда начался (None — начнётся со следующего кадра).
struct Fly {
    from: (Pos2, f32),
    to: (Pos2, f32),
    start: Option<f64>,
}

pub struct Scene<'a> {
    pub markers: &'a [Marker],
    pub state: &'a HashMap<i64, String>,
    pub route: &'a [Marker],
    pub target: Option<&'a Marker>,
    pub pose: Option<&'a PlayerPose>,
    pub show_codes: bool,
    pub style: &'a super::markerstyle::MarkerStyle,
}

#[derive(Default)]
pub struct MapOutput {
    pub clicked: Option<i64>,
}

/// Во сколько раз уменьшать подложку: не меньше TEX_DIV и так, чтобы сторона текстуры влезала в видеокарту.
fn tex_div(l: &MapLayout) -> usize {
    let mut d = TEX_DIV;
    while l.width().max(l.height()) / d > MAX_TEX_SIDE {
        d *= 2;
    }
    d
}

fn load_tiles(dir: PathBuf) -> Option<(egui::ColorImage, MapLayout)> {
    let div = tex_div(&MapLayout::scan(&dir)?);
    let (layout, w, h, px) = crate::maplayout::assemble_rgb(&dir, div, [0x12, 0x14, 0x18])?;
    let px = px.into_iter().map(|[r, g, b]| Color32::from_rgb(r, g, b)).collect();
    Some((egui::ColorImage::new([w, h], px), layout))
}

impl MapView {
    pub fn new(tiles: PathBuf) -> MapView {
        let layout = MapLayout::scan(&tiles).unwrap_or_else(crate::maplayout::current);
        let (tx, rx) = channel();
        let shift = crate::sewer::Offset::read(&tiles);
        std::thread::spawn(move || {
            let city = load_tiles(tiles);
            let floors = crate::sewer::FLOORS.iter().map(|floor| {
                let src = floor.image();
                let img = image::imageops::resize(&src, src.width()/2, src.height()/2, image::imageops::FilterType::Triangle);
                egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
            }).collect();
            let _ = tx.send(Tiles { city, floors });
        });
        MapView {
            center: pos2(layout.width() as f32 / 2.0, layout.height() as f32 / 2.0),
            zoom: 0.2,
            fitted: false,
            fly: None,
            tex: None,
            shift,
            floors: Vec::new(),
            level: 0,
            last_area: Vec2::ZERO,
            manual: false,
            loading: Some(rx),
            last_target: None,
            had_pose: false,
            layout,
            hover: None,
            bounds: None,
            reserved: Vec::new(),
        }
    }

    /// Принять загруженную подложку (вызывать каждый кадр, даже если карта не на экране).
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(Tiles { city: img, floors }) => {
                    self.floors = floors.into_iter().enumerate().map(|(i, image)| {
                        ctx.load_texture(&crate::sewer::FLOORS[i].slug, image, egui::TextureOptions::LINEAR)
                    }).collect();
                    if let Some((_, l)) = &img {
                        self.layout = *l;
                    }
                    self.tex = img.map(|(i, _)| {
                        ctx.load_texture(
                            "map",
                            i,
                            egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR },
                        )
                    });
                    self.loading = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.loading = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
    }

    /// Размер карты в ед. карты.
    pub fn size(&self) -> Vec2 {
        vec2(self.layout.width() as f32, self.layout.height() as f32)
    }

    pub fn texture(&self, floor: Option<usize>) -> Option<(egui::TextureId, Rect)> {
        if let Some(i) = floor {
            let tex = self.floors.get(i)?;
            let [l,t,r,b] = self.shift.bounds(i);
            return Some((tex.id(), Rect::from_min_max(pos2(l as f32,t as f32),pos2(r as f32,b as f32))));
        }
        Some((self.tex.as_ref()?.id(), Rect::from_min_size(Pos2::ZERO, self.size())))
    }

    pub fn marker_floor(&self, m: &Marker, level: u8) -> Option<usize> {
        self.shift.floor(m).or_else(|| {
            if m.layer != "sewer" {return None;}
            crate::sewer::FLOORS.iter().enumerate().position(|(i, floor)| {
                let [l,t,r,b] = self.shift.bounds(i);
                floor.level == level.max(1) && (l..=r).contains(&m.x) && (t..=b).contains(&m.y)
            })
        })
    }

    pub fn reset_framing(&mut self) {
        self.fly = None;
        self.manual = false;
        self.fitted = false;
    }

    /// Подложка ещё грузится
    pub fn loading(&self) -> bool {
        self.loading.is_some()
    }

    /// Карта целиком в область (по меньшей стороне, с полями).
    pub fn fit(&mut self, rect: Rect) {
        self.fly = None;
        let b = self.bounds.unwrap_or(Rect::from_min_size(Pos2::ZERO, self.size())).expand2(vec2(120.0, 120.0));
        self.center = b.center();
        self.zoom = (rect.width() / b.width()).min(rect.height() / b.height());
    }

    /// Масштаб кнопками «+ / −» (вокруг центра).
    pub fn zoom_by(&mut self, k: f32) {
        self.manual = true;
        let (center, zoom) = self.goal();
        self.fly_to(center, (zoom * k).clamp(0.02, 6.0));
    }

    pub fn focus(&mut self, x: f64, y: f64, min_zoom: f32) {
        self.manual = true;
        let zoom = self.goal().1.max(min_zoom);
        self.fly_to(pos2(x as f32, y as f32), zoom);
    }

    /// Где карта окажется после перелёта: частые нажатия «+» складываются, а не теряются.
    fn goal(&self) -> (Pos2, f32) {
        self.fly.as_ref().map_or((self.center, self.zoom), |f| f.to)
    }

    fn fly_to(&mut self, center: Pos2, zoom: f32) {
        if anim::enabled() {
            self.fly = Some(Fly { from: (self.center, self.zoom), to: (center, zoom), start: None });
        } else {
            (self.center, self.zoom) = (center, zoom);
        }
    }

    /// Шаг перелёта; true — ещё летим.
    fn step(&mut self, now: f64) -> bool {
        let Some(f) = &mut self.fly else { return false };
        let t = anim::phase(now, *f.start.get_or_insert(now), anim::SLOW);
        if t >= 1.0 {
            (self.center, self.zoom) = f.to;
            self.fly = None;
            return false;
        }
        let k = anim::ease(t);
        self.center = f.from.0 + (f.to.0 - f.from.0) * k;
        // масштаб — в равных долях «во сколько раз», иначе приближение кажется рывком
        self.zoom = f.from.1 * (f.to.1 / f.from.1).powf(k);
        true
    }

    fn to_screen(&self, rect: Rect, x: f32, y: f32) -> Pos2 {
        rect.center() + (vec2(x, y) - self.center.to_vec2()) * self.zoom
    }

    fn to_map(&self, rect: Rect, p: Pos2) -> Pos2 {
        self.center + (p - rect.center()) / self.zoom
    }

    /// При первом открытии показываем окрестности цели. Когда придёт позиция,
    /// вмещаем обоих. Последующие измерения не мешают ручному перемещению карты.
    fn frame_route(&mut self, rect: Rect, scene: &Scene) {
        if rect.width() <= 10. || rect.height() <= 10. {
            return;
        }
        let id = scene.target.map(|m| m.id);
        let acquiring_target = id.is_some() && self.last_target.is_none();
        let changed = id != self.last_target || (scene.pose.is_some() && !self.had_pose);
        self.last_target = id;
        self.had_pose = scene.pose.is_some();
        let smaller = rect.width() < self.last_area.x || rect.height() < self.last_area.y;
        self.last_area = rect.size();
        if self.fitted && !changed && (!smaller || self.manual) {
            return;
        }
        self.manual = false;
        let player = scene.pose.map(|p| pos2(p.x as f32, p.y as f32));
        let target = scene.target.map(|m| pos2(m.x as f32, m.y as f32));
        if let Some(anchor) = target.or(player) {
            let here = player.unwrap_or(anchor);
            let center = anchor + (here - anchor) * 0.5;
            // Рамка вокруг цели не должна оказываться под выбором слоя или под кнопками.
            let span = (rect.size() * 0.72).min((rect.size() - vec2(156., 166.)).max(Vec2::splat(48.)));
            let delta = (anchor - here).abs();
            let limit = (span.x / delta.x.max(1.)).min(span.y / delta.y.max(1.));
            let mut distances: Vec<_> = scene
                .markers
                .iter()
                .map(|m| {
                    let d = (pos2(m.x as f32, m.y as f32) - center).abs();
                    (d.x / rect.width()).max(d.y / rect.height())
                })
                .collect();
            // Сколько точек реально видно в прямоугольном окне, а не в окружности.
            let count = ((rect.area() / 22_000.).round() as usize).clamp(10, 28);
            let local = if distances.len() > count {
                let (_, edge, _) = distances.select_nth_unstable_by(count, f32::total_cmp);
                (0.5 / (*edge).max(0.01)).clamp(0.33, 1.45)
            } else {
                0.78
            };
            if self.fitted {
                let safe = Rect::from_center_size(rect.center(), span);
                if acquiring_target || ![anchor, here].iter().all(|q| safe.contains(self.to_screen(rect, q.x, q.y))) {
                    self.fly_to(center, self.goal().1.max(local).min(limit));
                }
            } else {
                self.center = center;
                self.zoom = local.min(limit);
            }
        } else if !self.fitted {
            self.fit(rect);
        }
        self.fitted = true;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, scene: &Scene) -> MapOutput {
        let mut out = MapOutput::default();
        self.poll(ui.ctx());
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.frame_route(rect, scene);
        if self.step(ui.input(|i| i.time)) {
            ui.ctx().request_repaint();
        }
        // управление
        if resp.dragged() {
            self.manual = true;
            self.fly = None;
            self.center -= resp.drag_delta() / self.zoom;
        }
        if resp.hovered() {
            let (scroll, pointer) = ui.input(|i| (i.smooth_scroll_delta.y, i.pointer.hover_pos()));
            if scroll != 0.0 {
                self.fly = None;
                if let Some(p) = pointer {
                    self.manual = true;
                    let before = self.to_map(rect, p);
                    let min_zoom = (rect.width() / self.size().x).min(rect.height() / self.size().y) * 0.5;
                    self.zoom = (self.zoom * (scroll * 0.0025).exp()).clamp(min_zoom, 6.0);
                    let after = self.to_map(rect, p);
                    self.center += before - after;
                }
            }
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, egui::CornerRadius::same(theme::radius::MD), if self.tex.is_some() { color::MAP_EMPTY } else { color::BG });
        if let Some(tex) = &self.tex {
            let a = self.to_screen(rect, 0.0, 0.0);
            let b = self.to_screen(rect, self.size().x, self.size().y);
            let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
            let city_tint = if self.level == 0 { Color32::from_rgb(213, 202, 222) } else { Color32::from_rgb(53, 47, 66) };
            painter.image(tex.id(), Rect::from_min_max(a, b), uv, city_tint);
            if self.level > 0 {
                for (i,floor) in crate::sewer::FLOORS.iter().enumerate() {
                    if floor.level != self.level {continue;}
                    if let Some((id, bounds)) = self.texture(Some(i)) {
                        let a = self.to_screen(rect, bounds.left(), bounds.top());
                        let b = self.to_screen(rect, bounds.right(), bounds.bottom());
                        let area = Rect::from_min_max(a,b);
                        if area.intersects(rect) {
                            painter.image(id, area, uv, Color32::WHITE);
                        }
                    }
                }
            }
            painter.rect_filled(rect, 0., Color32::from_rgba_unmultiplied(27, 19, 44, 100));
        } else {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if self.loading.is_some() {
                    crate::t!("Загружаю карту…", "Loading the map…")
                } else {
                    crate::t!("Нет тайлов карты", "No map tiles")
                },
                theme::regular(theme::font::BODY),
                color::TEXT_MUTED,
            );
        }

        let s = self.zoom;
        let screen = |m: &Marker| self.to_screen(rect, m.x as f32, m.y as f32);
        let view = rect.expand(38.);
        let player = scene.pose.map(|p| self.to_screen(rect, p.x as f32, p.y as f32));
        let target = scene.target.map(screen);
        let near: Vec<_> = scene.target.into_iter().chain(scene.route.iter().filter(|m| Some(m.id) != self.last_target)).take(NEAR_STOPS).collect();
        let near_pts: Vec<_> = near.iter().map(|m| screen(m)).collect();
        if scene.route.len() > NEAR_STOPS {
            let pts: Vec<Pos2> = scene.route.iter().map(screen).collect();
            painter.add(Shape::line(pts, Stroke::new(1.3, color::TARGET.gamma_multiply(0.24))));
        }
        // Сначала прокладываем маршрут под значками. Непрерывный участок — до цели.
        for pair in near_pts.windows(2) {
            let seg = [pair[0], pair[1]];
            if !view.intersects(Rect::from_two_pos(seg[0], seg[1])) || seg[0].distance(seg[1]) < 1. {
                continue;
            }
            painter.line_segment(seg, Stroke::new(5., Color32::from_black_alpha(126)));
            painter.add(Shape::dashed_line(&seg, Stroke::new(2.4, Color32::from_rgb(255, 229, 241)), 4., 6.));
        }
        if let (Some(a), Some(b)) = (player, target) {
            painter.line_segment([a, b], Stroke::new(6., Color32::from_black_alpha(140)));
            painter.line_segment([a, b], Stroke::new(3.8, color::TARGET));
        }
        let pointer = resp.hover_pos().filter(|p| !self.reserved.iter().any(|r| r.contains(*p)));
        let mut hover: Option<(f32, i64)> = None;
        let mut occupied = self.reserved.clone();
        let mut dots = Vec::new();
        let mut icons = Vec::new();
        let circle = (7.6 * s.powf(0.25)).clamp(3.2, 7.) * scene.style.size;
        let size = (markerstyle::icon_px(scene.style.size, s * 4.) * 1.33).clamp(15., 46.);
        let active_size = if scene.style.icons { size + 10. } else { circle * 2. + 5. };
        let mut visible: Vec<_> =
            scene.markers.iter().filter(|m| Some(m.id) != self.last_target).map(|m| (m, screen(m))).filter(|(_, q)| view.contains(*q)).collect();
        // На обзорном масштабе второстепенные точки сохраняем кликабельными,
        // но не закрываем ими остановки, игрока и соседние значки.
        let sparse = visible.len() as f32 * size * size < rect.area() * 0.43;
        if let Some(q) = player {
            occupied.push(Rect::from_center_size(q, Vec2::splat(28.)));
        }
        if let Some(q) = target {
            occupied.push(Rect::from_center_size(q, Vec2::splat(active_size + 9.)));
        }
        visible.sort_by_cached_key(|(m, _)| {
            (
                self.hover != Some(m.id),
                near.iter().position(|v| v.id == m.id).unwrap_or(NEAR_STOPS),
                scene.state.get(&m.id).is_some_and(|st| st == "collected"),
                m.id,
            )
        });
        let mut hit = |q: Pos2, radius: f32, id: i64| {
            if let Some(p) = pointer {
                let d = p.distance(q);
                if d <= radius + 3. && hover.is_none_or(|h| d < h.0) {
                    hover = Some((d, id));
                }
            }
        };
        for (m, q) in visible {
            let hot = self.hover == Some(m.id);
            let state = scene.state.get(&m.id).map(String::as_str).unwrap_or("remaining");
            let collected = state == "collected";
            let d = size
                * if collected {
                    0.68
                } else if hot {
                    1.14
                } else {
                    1.
                };
            let area = Rect::from_center_size(q, Vec2::splat(d * 0.80));
            let badge = scene.style.icons
                && (hot || ((sparse || near.iter().any(|v| v.id == m.id)) && !occupied.iter().any(|other| area.intersects(*other))));
            if badge {
                occupied.push(area);
                icons.push((m, q, d, state));
                hit(q, d * 0.5, m.id);
            } else {
                let r = if scene.style.icons {
                    (d * 0.14).clamp(2.2, 5.)
                } else {
                    circle
                        * if hot {
                            1.35
                        } else if collected {
                            0.85
                        } else {
                            1.
                        }
                };
                dots.push((m, q, r, state));
                hit(q, r, m.id);
            }
        }
        for (m, q, r, state) in dots {
            paint_dot(&painter, q, r, m, scene.style, state);
            if scene.show_codes && state != "collected" && s > 0.35 {
                paint_code(&painter, m, q, r);
            }
        }
        for (m, q, d, state) in icons.into_iter().rev() {
            paint_symbol(&painter, q, d, m, scene.style, state, false);
            if scene.show_codes && state != "collected" && s > 0.35 {
                paint_code(&painter, m, q, d * 0.5);
            }
        }
        // Номера не заслоняют символы на мелком масштабе.
        for (k, q) in near_pts.iter().enumerate() {
            if !view.contains(*q) || (k == 0 && target.is_some()) {
                continue;
            }
            let delta = if scene.style.icons { size * 0.38 } else { circle + 5. };
            let c = *q + vec2(delta, delta);
            let tag = Rect::from_center_size(c, Vec2::splat(16.));
            if target.is_some_and(|t| t.distance(c) < active_size * 0.5 + 17.)
                || player.is_some_and(|t| t.distance(c) < 24.)
                || self.reserved.iter().any(|r| r.intersects(tag))
                || occupied.iter().any(|r| !r.contains(*q) && r.intersects(tag))
            {
                continue;
            }
            painter.circle(c, 7.8, color::TARGET, Stroke::new(1.2, Color32::from_black_alpha(205)));
            painter.text(c, egui::Align2::CENTER_CENTER, (k + 1).to_string(), theme::semibold(11.0), color::ACTION_INK);
            occupied.push(tag);
        }
        if let (Some(m), Some(q)) = (scene.target, target) {
            let radius = active_size * 0.5;
            hit(q, radius + 3., m.id);
            if view.contains(q) {
                painter.circle_filled(q, radius + 10., color::TARGET.gamma_multiply(0.23));
                painter.circle(q, radius + 3., Color32::from_rgba_unmultiplied(26, 14, 32, 194), Stroke::new(2.2, color::TARGET));
                if scene.style.icons {
                    let state = scene.state.get(&m.id).map(String::as_str).unwrap_or("remaining");
                    paint_symbol(&painter, q, active_size, m, scene.style, state, true);
                } else {
                    painter.circle_filled(q, radius - 1., scene.style.color(&glossary::group_of(m.type_id)));
                }
                if scene.show_codes {
                    paint_code(&painter, m, q, radius + 3.);
                }
                if let Some(p) = scene.pose {
                    let text = crate::tf!("{:.0} ед.", "{:.0} units", m.dist2d(p.x, p.y));
                    distance_tag(&painter, rect, &occupied, q, radius, text);
                }
            }
        }
        if let (Some(p), Some(q)) = (scene.pose, player) {
            paint_player(&painter, q, p.heading);
        }

        self.hover = hover.map(|h| h.1);
        if let Some(id) = self.hover {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if let Some(m) = scene.markers.iter().find(|m| m.id == id) {
                let st = scene.state.get(&m.id).map(String::as_str).unwrap_or("remaining");
                let resp = resp.clone();
                resp.on_hover_ui_at_pointer(|ui| marker_tooltip(ui, m, st, scene.show_codes));
            }
            if ui.input(|i| i.pointer.primary_clicked()) {
                out.clicked = Some(id);
            }
        }
        out
    }
}

fn state_accent(state: &str) -> Option<Color32> {
    match state {
        "postponed" => Some(color::WARN),
        "review" => Some(color::REVIEW),
        _ => None,
    }
}

pub(super) fn paint_dot(painter: &egui::Painter, q: Pos2, r: f32, m: &Marker, style: &MarkerStyle, state: &str) {
    let base = state_accent(state).unwrap_or_else(|| style.color(&glossary::group_of(m.type_id)));
    let c = markerstyle::dim(base, markerstyle::dim_for(state, m.status == "disputed"));
    let edge = Stroke::new(1.2, Color32::from_black_alpha(208));
    if m.layer == "sewer" {
        let rc = Rect::from_center_size(q, Vec2::splat(r * 2.));
        painter.rect(rc, 1.5, c, edge, egui::StrokeKind::Outside);
    } else {
        painter.circle(q, r, c, edge);
    }
}

pub(super) fn paint_symbol(p: &egui::Painter, c: Pos2, d: f32, m: &Marker, style: &MarkerStyle, state: &str, active: bool) {
    if state == "collected" && !active {
        let mint = Color32::from_rgb(181, 230, 213);
        p.circle(c, d * 0.48, Color32::from_rgb(25, 37, 42), Stroke::new(1., mint));
        p.add(Shape::line(vec![c + vec2(-0.23, -0.01) * d, c + vec2(-0.05, 0.16) * d, c + vec2(0.23, -0.16) * d], Stroke::new(1.8, mint)));
        return;
    }
    let group = glossary::group_of(m.type_id);
    let custom = style.is_custom(&group).then(|| style.color(&group));
    let ring = state_accent(state).or(active.then_some(color::TARGET));
    sigils::paint(p, c, d, sigils::symbol(m.type_id, &group), custom, markerstyle::dim_for(state, m.status == "disputed"), ring);
}

fn paint_code(p: &egui::Painter, m: &Marker, q: Pos2, r: f32) {
    if let Some(code) = &m.code {
        let g = p.layout_no_wrap(code.clone(), theme::semibold(11.), color::TEXT);
        let label = Rect::from_min_size(q + vec2(r + 3., -r - g.size().y), g.size());
        p.rect_filled(label.expand(2.), 4., color::HEADER);
        p.galley(label.min, g, color::TEXT);
    }
}

fn distance_tag(p: &egui::Painter, view: Rect, occupied: &[Rect], q: Pos2, radius: f32, text: String) {
    let g = p.layout_no_wrap(text, theme::semibold(12.), color::TEXT);
    let size = g.size() + vec2(16., 8.);
    let offset = size * 0.5 + Vec2::splat(radius + 12.);
    let choices = [vec2(0., -offset.y), vec2(0., offset.y), vec2(offset.x, 0.), vec2(-offset.x, 0.)];
    let label = choices
        .into_iter()
        .map(|v| Rect::from_center_size(q + v, size))
        .find(|r| view.contains_rect(*r) && !occupied.iter().any(|other| r.intersects(*other)));
    if let Some(r) = label {
        p.rect(r, 7., Color32::from_rgb(27, 20, 32), Stroke::new(1., color::TARGET.gamma_multiply(0.60)), egui::StrokeKind::Inside);
        p.galley(r.min + vec2(8., 4.), g, color::TEXT);
    }
}

fn paint_player(p: &egui::Painter, q: Pos2, heading: Option<f64>) {
    let Some(h) = heading else {
        p.circle(q, 7., color::PLAYER, Stroke::new(2., Color32::WHITE));
        return;
    };
    let (sn, cs) = (h as f32).to_radians().sin_cos();
    let rot = |x: f32, y: f32| q + vec2(x * cs - y * sn, x * sn + y * cs);
    let mut cone = egui::Mesh::default();
    cone.colored_vertex(q, color::PLAYER.gamma_multiply(0.48));
    cone.colored_vertex(rot(-43., -84.), Color32::TRANSPARENT);
    cone.colored_vertex(rot(43., -84.), Color32::TRANSPARENT);
    cone.add_triangle(0, 1, 2);
    p.add(Shape::mesh(cone));
    let a = rot(0., -15.);
    let b = rot(13., 13.);
    let c = rot(0., 7.);
    let d = rot(-13., 13.);
    p.add(Shape::closed_line(vec![a, b, c, d], Stroke::new(4.5, Color32::from_black_alpha(110))));
    p.add(Shape::convex_polygon(vec![a, b, c], color::PLAYER, Stroke::NONE));
    p.add(Shape::convex_polygon(vec![a, c, d], color::PLAYER, Stroke::NONE));
    p.line_segment([a, c], Stroke::new(1.4, color::PLAYER));
    p.add(Shape::closed_line(vec![a, b, c, d], Stroke::new(2., Color32::WHITE)));
}

/// Точка в заданном состоянии — образец для вкладки «Маркеры» (те же цвета, кольца и приглушение, что на карте).
pub fn paint_marker(p: &egui::Painter, c: Pos2, type_id: i64, group: &str, state: &str, style: &super::markerstyle::MarkerStyle) {
    let dim = super::markerstyle::dim_for(state, false);
    let shrink = if state == "collected" { 0.85 } else { 1.0 };
    let accent = match state {
        "postponed" => Some(color::WARN),
        "review" => Some(color::REVIEW),
        _ => None,
    };
    let base = style.color(group);
    if style.icons {
        let custom = style.is_custom(group).then_some(base);
        sigils::paint(p, c, markerstyle::icon_px(style.size, 1.) * shrink, sigils::symbol(type_id, group), custom, dim, accent);
    } else {
        p.circle(
            c,
            7.0 * style.size * shrink,
            super::markerstyle::dim(accent.unwrap_or(base), dim),
            Stroke::new(1.2, Color32::from_rgb(0x07, 0x08, 0x0a)),
        );
    }
}

pub fn marker_tooltip(ui: &mut egui::Ui, m: &Marker, state: &str, show_codes: bool) {
    // Одинаковые правила в карточке, на стрелке и здесь: код может быть частью исходной подсказки.
    let info = super::overlay::ArrowInfo::for_marker(m, show_codes);
    ui.horizontal(|ui| {
        let (slot, _) = ui.allocate_exact_size(Vec2::splat(23.), Sense::hover());
        paint_task_badge(ui.painter(), slot.center(), 22., m.type_id);
        ui.label(egui::RichText::new(format!("{}  {}", info.number, info.title)).font(theme::semibold(theme::font::BODY)));
    });
    ui.label(theme::muted(format!("{} · {}", info.area, crate::profile::status_name(state))));
    if !info.code.is_empty() {
        ui.label(egui::RichText::new(crate::tf!("Код: {}", "Code: {}", info.code)).color(color::TARGET));
    }
    if !info.hint.is_empty() {
        ui.add(egui::Label::new(theme::muted(&m.hint)).wrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> MapView {
        let (_, rx) = channel();
        MapView {
            center: pos2(0.0, 0.0),
            zoom: 0.5,
            fitted: true,
            fly: None,
            tex: None,
            shift: crate::sewer::Offset::default(),
            floors: Vec::new(),
            level: 0,
            last_area: Vec2::ZERO,
            manual: false,
            loading: Some(rx),
            layout: crate::maplayout::current(),
            last_target: None,
            had_pose: false,
            hover: None,
            bounds: None,
            reserved: Vec::new(),
        }
    }

    #[test]
    fn first_view_fits_target_and_player_without_overriding_a_manual_pan() {
        let mut map = view();
        map.fitted = false;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(420., 300.));
        let markers = [Marker::simple(7, 2600., 1850., 2, "surface", "verified", "Felix")];
        let style = MarkerStyle::from_config(&serde_json::Value::Null);
        let pose = PlayerPose::at(1600., 1450.);
        let mut scene =
            Scene { markers: &markers, state: &HashMap::new(), route: &[], target: markers.first(), pose: None, show_codes: true, style: &style };
        map.frame_route(rect, &scene);
        assert_eq!(map.center, pos2(2600., 1850.));
        scene.pose = Some(&pose);
        map.frame_route(rect, &scene);
        map.step(1.);
        map.step(2.);
        assert!(rect.contains(map.to_screen(rect, 1600., 1450.)));
        assert!(rect.contains(map.to_screen(rect, 2600., 1850.)));
        map.center = pos2(3700., 2700.);
        map.frame_route(rect, &scene);
        assert_eq!(map.center, pos2(3700., 2700.));
        assert!(map.fly.is_none());
    }

    #[test]
    fn flight_ends_exactly_at_goal_and_zoom_presses_add_up() {
        let mut m = view();
        m.focus(1000.0, 400.0, 0.9);
        assert!(m.step(10.0));
        assert!(m.step(10.1));
        assert!(m.center.x > 0.0 && m.center.x < 1000.0);
        assert!(!m.step(11.0));
        assert_eq!((m.center, m.zoom), (pos2(1000.0, 400.0), 0.9));
        // второе нажатие до конца перелёта считается от цели, а не от промежуточного масштаба
        m.zoom_by(2.0);
        m.step(12.0);
        m.zoom_by(2.0);
        m.step(12.0);
        m.step(13.0);
        assert!((m.zoom - 3.6).abs() < 1e-4);
        assert_eq!(m.center, pos2(1000.0, 400.0));
    }
}
