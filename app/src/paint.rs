//! Drawing helpers: EXIF orientation applied on the GPU through texture coordinates, stars, text.

use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2, pos2, vec2};

/// Displayed size of an image of `size` pixels under EXIF `orientation` (5–8 swap the sides).
pub fn oriented_size(size: [usize; 2], orientation: u8) -> Vec2 {
    let (w, h) = (size[0] as f32, size[1] as f32);
    if (5..=8).contains(&orientation) { vec2(h, w) } else { vec2(w, h) }
}

/// Texture coordinates for the display corners top-left, top-right, bottom-right, bottom-left.
fn corner_uvs(orientation: u8) -> [Pos2; 4] {
    let (a, b, c, d) = (pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0));
    match orientation {
        2 => [b, a, d, c],
        3 => [c, d, a, b],
        4 => [d, c, b, a],
        5 => [a, d, c, b],
        6 => [d, a, b, c],
        7 => [c, b, a, d],
        8 => [b, c, d, a],
        _ => [a, b, c, d],
    }
}

/// Paints `tex` into `rect` (already in displayed proportions), rotated/mirrored per `orientation`.
pub fn image(painter: &Painter, tex: TextureId, rect: Rect, orientation: u8, tint: Color32) {
    let uv = corner_uvs(orientation);
    let mut mesh = Mesh::with_texture(tex);
    for (pos, uv) in [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()].into_iter().zip(uv) {
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: tint });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(mesh));
}

/// Paints the part of the image given by `sub` (in normalised *display* coordinates, 0..1) into
/// `rect`. Used by the loupe: the visible crop is mapped back through the EXIF orientation.
pub fn image_part(painter: &Painter, tex: TextureId, rect: Rect, orientation: u8, sub: Rect, tint: Color32) {
    let [tl, tr, _, bl] = corner_uvs(orientation);
    let map = |u: f32, v: f32| pos2(tl.x + u * (tr.x - tl.x) + v * (bl.x - tl.x), tl.y + u * (tr.y - tl.y) + v * (bl.y - tl.y));
    let uv = [map(sub.min.x, sub.min.y), map(sub.max.x, sub.min.y), map(sub.max.x, sub.max.y), map(sub.min.x, sub.max.y)];
    let mut mesh = Mesh::with_texture(tex);
    for (pos, uv) in [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()].into_iter().zip(uv) {
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: tint });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(mesh));
}

/// Largest rect of `content` proportions that fits centred in `bounds`.
pub fn fit_rect(bounds: Rect, content: Vec2) -> Rect {
    if content.x <= 0.0 || content.y <= 0.0 {
        return bounds;
    }
    let s = (bounds.width() / content.x).min(bounds.height() / content.y);
    Rect::from_center_size(bounds.center(), content * s)
}

/// A five-pointed star centred at `c` with outer radius `r`.
pub fn star(painter: &Painter, c: Pos2, r: f32, filled: bool, color: Color32) {
    let mut pts = Vec::with_capacity(10);
    for i in 0..10 {
        let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let rad = if i % 2 == 0 { r } else { r * 0.45 };
        pts.push(c + vec2(ang.cos(), ang.sin()) * rad);
    }
    if filled {
        // Convex fan from the centre keeps the concave star correct.
        let mut mesh = Mesh::default();
        mesh.colored_vertex(c, color);
        for p in &pts {
            mesh.colored_vertex(*p, color);
        }
        for i in 0..10u32 {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
        }
        painter.add(Shape::mesh(mesh));
    } else {
        pts.push(pts[0]);
        painter.add(Shape::line(pts, Stroke::new(1.0, color)));
    }
}

/// A row of five stars, `rating` of them filled, starting at `left_center`. Returns each star's rect.
pub fn stars(painter: &Painter, left_center: Pos2, r: f32, rating: i8, on: Color32, off: Color32, show_empty: bool) -> [Rect; 5] {
    let mut rects = [Rect::NOTHING; 5];
    for (i, slot) in rects.iter_mut().enumerate() {
        let c = left_center + vec2(r + i as f32 * r * 2.3, 0.0);
        let filled = (i as i8) < rating;
        if filled || show_empty {
            star(painter, c, r, filled, if filled { on } else { off });
        }
        *slot = Rect::from_center_size(c, Vec2::splat(r * 2.2));
    }
    rects
}

/// Single-line text clipped with an ellipsis to `max_width`.
pub fn text_clipped(painter: &Painter, pos: Pos2, text: &str, size: f32, color: Color32, max_width: f32, align_center: bool) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), egui::FontId::proportional(size), color);
    job.wrap = egui::text::TextWrapping { max_width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = painter.layout_job(job);
    let x = if align_center { pos.x - galley.size().x / 2.0 } else { pos.x };
    painter.galley(pos2(x, pos.y), galley, color);
}
