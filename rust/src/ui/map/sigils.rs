//! Значки «Ночного атласа». Сетка 40 × 40, светлый силуэт на непрозрачном ромбе.
//! В маленьком масштабе остаются только крупные детали.

use crate::ui::markerstyle::{dim, mix};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, vec2};

pub(super) fn symbol(type_id: i64, group: &str) -> &str {
    match type_id {
        16 => "balloon",
        17 => "parcel",
        22 => "picture",
        26 => "check",
        101 => "pin",
        102 => "speech",
        121 | 122 => "shop",
        123 => "sewer",
        _ => group,
    }
}

fn palette(name: &str) -> (Color32, Color32) {
    let rgb = Color32::from_rgb;
    match name {
        "chest" => (rgb(51, 70, 96), rgb(214, 230, 255)),
        "balloon" => (rgb(100, 66, 41), rgb(255, 218, 147)),
        "puzzle" => (rgb(34, 70, 100), rgb(158, 218, 252)),
        "safe" => (rgb(71, 56, 95), rgb(210, 184, 254)),
        "mail" | "parcel" => (rgb(30, 73, 72), rgb(172, 241, 207)),
        "shop" | "store" => (rgb(110, 62, 49), rgb(255, 196, 152)),
        "combat" => (rgb(91, 35, 55), rgb(255, 159, 174)),
        "lore" | "picture" | "check" => (rgb(73, 53, 78), rgb(246, 186, 244)),
        _ => (rgb(56, 60, 71), rgb(210, 216, 228)),
    }
}

pub(super) fn paint(p: &Painter, c: Pos2, size: f32, name: &str, custom: Option<Color32>, fade: f32, ring: Option<Color32>) {
    let (mut plate, mut rim) = palette(name);
    if let Some(color) = custom {
        plate = mix(Color32::from_rgb(19, 18, 29), color, 0.42);
        rim = mix(color, Color32::WHITE, 0.26);
    }
    plate = dim(plate, fade * 0.42);
    let rim = ring.unwrap_or_else(|| dim(rim, fade));
    let ink = dim(Color32::WHITE, fade);
    let unit = size / 40.0;
    let pt = |x: f32, y: f32| c + vec2(x - 20.0, y - 20.0) * unit;
    let path = |points: &[(f32, f32)]| points.iter().map(|&(x, y)| pt(x, y)).collect::<Vec<_>>();
    let fill = |points: &[(f32, f32)], color| {
        p.add(Shape::convex_polygon(path(points), color, Stroke::NONE));
    };
    let rect = |l, t, r, b, color| {
        p.rect_filled(Rect::from_min_max(pt(l, t), pt(r, b)), 0.0, color);
    };
    let line = |points: &[(f32, f32)], w: f32, color| {
        p.add(Shape::line(path(points), Stroke::new((w * unit).max(1.0), color)));
    };
    let disc = |x, y, r: f32, color| {
        p.circle_filled(pt(x, y), r * unit, color);
    };
    let diamond = |r: f32, color| {
        fill(&[(20., 19. - r), (20. + r, 19.), (20., 19. + r), (20. - r, 19.)], color);
    };

    let edge = path(&[
        (17., 1.8),
        (20., 1.2),
        (23., 1.8),
        (25., 3.1),
        (37., 15.1),
        (38.4, 17.5),
        (38.8, 20.),
        (38.4, 22.5),
        (37., 24.9),
        (24., 37.7),
        (22., 38.7),
        (20., 39.),
        (18., 38.7),
        (16., 37.7),
        (3., 24.9),
        (1.6, 22.5),
        (1.2, 20.),
        (1.6, 17.5),
        (3., 15.1),
        (15., 3.1),
    ]);
    let w = if ring.is_some() { 2.2 } else { (unit * 1.45).clamp(1.0, 2.0) };
    p.add(Shape::convex_polygon(
        edge.iter().map(|q| *q + vec2(0., 0.9)).collect(),
        Color32::from_black_alpha(132),
        Stroke::new(w + 1.5, Color32::from_black_alpha(130)),
    ));
    p.add(Shape::convex_polygon(edge, plate, Stroke::new(w, rim)));
    match name {
        "chest" => {
            fill(&[(7., 18.), (7., 15.), (8., 12.), (11., 10.), (14., 9.), (26., 9.), (29., 10.), (32., 12.), (33., 15.), (33., 18.)], ink);
            rect(8., 20., 32., 28.5, ink);
            for x in [11., 26.5] {
                rect(x, 9., x + 2.5, 26., plate);
            }
            diamond(6., plate);
            diamond(3.6, ink);
            if size >= 27. {
                diamond(1.55, plate);
            }
        }
        "balloon" => {
            disc(20., 15., 10., ink);
            fill(&[(11., 19.), (29., 19.), (23., 26.), (17., 26.)], ink);
            rect(16.7, 28., 23.3, 31.5, ink);
            disc(20., 15., 7.4, plate);
            fill(&[(20., 7.), (23.2, 13.), (23., 17.), (20., 24.), (17., 17.), (16.8, 13.)], ink);
        }
        "puzzle" => {
            disc(20., 14., 9.4, ink);
            fill(&[(11.8, 18.), (28.2, 18.), (24., 24.5), (16., 24.5)], ink);
            disc(20., 14., 6.7, plate);
            fill(&[(14.5, 17.), (25.5, 17.), (22., 22.), (18., 22.)], plate);
            fill(&[(20., 9.), (22., 14.), (20., 19.), (18., 14.)], ink);
            fill(&[(15., 14.), (20., 12.), (25., 14.), (20., 16.)], ink);
            rect(16., 26.5, 24., 29., ink);
            if size >= 23. {
                fill(&[(17., 31.), (23., 31.), (20., 34.)], ink);
            }
        }
        "safe" => {
            p.rect_filled(Rect::from_min_max(pt(8.5, 8.5), pt(31.5, 30.5)), (unit * 3.).round() as u8, ink);
            rect(11.4, 11.4, 28.6, 27.6, plate);
            disc(18.4, 19.5, 5.8, ink);
            disc(18.4, 19.5, 2.8, plate);
            if size >= 23. {
                rect(25., 16., 27., 23., ink);
                for y in [13., 22.] {
                    rect(6.6, y, 9., y + 4., ink);
                }
            }
        }
        "combat" => {
            for a in [1.0, -1.0] {
                let x = |v: f32| 20. + v * a;
                fill(&[(x(-12.), 7.), (x(-6.), 9.), (x(7.), 22.), (x(4.), 25.), (x(-10.), 11.)], ink);
                line(&[(x(3.), 29.), (x(10.), 22.)], 3., ink);
                line(&[(x(6.), 25.), (x(10.), 29.)], 3.4, ink);
            }
        }
        "mail" => {
            disc(13., 14., 4.3, ink);
            fill(&[(5., 13.), (13., 12.), (10., 16.)], ink);
            fill(&[(9., 14.), (16., 11.), (24., 20.), (29., 29.), (16., 24.)], ink);
            fill(&[(15., 19.), (33., 10.), (30., 17.), (23., 22.), (17., 22.)], ink);
            fill(&[(12., 19.), (20., 23.), (22., 31.)], ink);
            disc(13., 13., 1.3, plate);
            if size >= 24. {
                line(&[(19., 19.), (28., 15.)], 1.8, plate);
            }
        }
        "parcel" => {
            line(&[(28., 22.), (28., 28.), (8., 28.), (8., 14.), (16., 14.)], 3., ink);
            fill(&[(12., 23.), (19., 13.), (34., 7.), (30., 15.), (23., 20.)], ink);
            fill(&[(13., 22.), (21., 17.), (32., 16.), (26., 21.)], ink);
        }
        "shop" | "store" => {
            rect(9.8, 19., 30.2, 29., ink);
            rect(12.6, 20., 27.4, 26., plate);
            rect(16., 22., 21., 28., ink);
            fill(&[(11., 9.), (29., 9.), (33., 17.), (7., 17.)], ink);
            for x in [10.3, 16.8, 23.2, 29.7] {
                disc(x, 17., 3.4, ink);
            }
            for a in [-1., 0., 1.] {
                line(&[(20. + a * 5., 12.), (20. + a * 6.5, 17.)], 2.2, plate);
            }
        }
        "lore" => {
            rect(11., 8., 29., 30., ink);
            rect(14., 13., 26., 15.5, plate);
            rect(14., 18., 26., 20.5, plate);
            rect(14., 23., 22., 25.5, plate);
        }
        "picture" => {
            rect(8., 11., 32., 28., ink);
            rect(11., 14., 29., 25., plate);
            disc(24., 17., 2., ink);
            fill(&[(11., 25.), (17., 17.), (24., 25.)], ink);
        }
        "check" => line(&[(9., 20.), (17., 27.), (30., 12.)], 4., ink),
        "pin" => {
            disc(20., 16., 9., ink);
            fill(&[(12., 20.), (28., 20.), (20., 32.)], ink);
            disc(20., 16., 4., plate);
        }
        "sewer" => {
            line(&[(10., 17.), (20., 26.), (30., 17.)], 3.4, ink);
            line(&[(20., 9.), (20., 24.)], 3.4, ink);
            rect(13., 29., 27., 31., ink);
        }
        "speech" => {
            p.rect_filled(Rect::from_min_max(pt(8., 11.), pt(32., 26.)), (unit * 5.).round() as u8, ink);
            fill(&[(13., 25.), (21., 25.), (13., 31.)], ink);
            for x in [14., 20., 26.] {
                disc(x, 18.5, 1.7, plate);
            }
        }
        _ => {
            diamond(11.5, ink);
            diamond(7., plate);
            diamond(3.5, ink);
        }
    }
}
