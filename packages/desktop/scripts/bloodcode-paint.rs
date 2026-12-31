// Inserted inside Rune's paint_leaf_icon, just after resolving the icon box.
// The existing group-press spring supplies progress even for a quick release.
// No per-frame SVG strings, allocations, new clocks or changes to hit testing.
if !self.reduced_motion && !has_rot_loop && drawn > 0.0 && ic.is_static()
    && self.scene.store().has(node_id, P_PRESS_SCALE)
{
    let pressure = ((1.0 - self.scene_get(node_id, P_PRESS_SCALE).unwrap_or(1.0)) / BLOODCODE_PRESS_DEPTH)
        .clamp(-0.16, 1.0);
    if pressure.abs() > 0.002
        && let Some(layers) = bloodcode_layers(ic.resolved().0.name)
    {
        let sign = if facing == crate::text::Facing::Mirrored { -1.0 } else { 1.0 };
        let (sin, cos) = turn.sin_cos();
        let unit = drawn * pressure / 24.0;
        let ink = premul(color, o, srgb);
        let mut sprites = [None, None, None, None];
        // Each SVG part has a stable atlas entry at its resting resolution.
        let pixels = raw_side.round().max(1.0) as u32;
        for (slot, part) in sprites.iter_mut().zip(layers) {
            let side = drawn * (1.0 + part.zoom * pressure);
            let inset = (drawn - side) * 0.5;
            let x = part.x * sign;
            let y = part.y;
            let at = [
                pos[0] + inset + (x * cos - y * sin) * unit,
                pos[1] + inset + (x * sin + y * cos) * unit,
            ];
            let source = crate::text::IconSource::Static(part.icon);
            if let Some(q) = self.text.icon_quad_facing_scaled_source(&source, pixels, at, facing, stroke_scale) {
                let angle = turn + sign * part.angle * pressure;
                *slot = Some(icon_inst_filtered(&q, at, side, angle, ink, clip, fade));
            }
        }
        // If the atlas cannot accommodate a part, draw the intact original below.
        if sprites[..layers.len()].iter().all(Option::is_some) {
            for sprite in sprites.into_iter().flatten() {
                self.push_icon(sprite);
            }
            return;
        }
    }
}
