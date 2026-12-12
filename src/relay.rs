//! Two silhouettes built around the same radio. Station hardware encloses a
//! stack of coils. Infection splits it open and grows roots into the deck.
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use crate::{
    assets_gen::GameAssets,
    level::LevelGrid,
    mesh_batch::{MaterialBatches, MeshBatch},
    sculpt,
};
use bevy::prelude::*;

fn beam(from: Vec3, to: Vec3, width: f32) -> Transform {
    let v = to - from;
    Transform::from_translation(from.lerp(to, 0.5))
        .with_rotation(Quat::from_rotation_arc(Vec3::Y, v.normalize()))
        .with_scale(Vec3::new(width, v.length(), width))
}

pub(crate) fn build_mast(g: &LevelGrid, a: &GameAssets, b: &mut MaterialBatches) {
    let t = a.theme_for_floor(g.floor);
    let base = g.tower_world();
    let at = |h| Transform::from_translation(base + Vec3::Y * h);
    let block = Mesh::from(Cuboid::default());
    let panel = Mesh::from(Rectangle::new(0.82, 1.36));
    let cage = sculpt::beveled_box(Vec3::new(0.96, 1.56, 0.18), 0.065);
    let fin = sculpt::wedge_plate(0.32, 3.8, 0.68, 0.54, 0.52, 0.66);
    // Keep the planted footprint tight around the collision column.
    b.add(&sculpt::tapered_prism(12, 0.74, 0.55, 3.6, true), &t.trim, at(1.8));
    b.add(&sculpt::tapered_prism(12, 0.44, 0.32, 10.6, true), &a.strip, at(8.7));
    let collar = sculpt::armored_ring(0.68, 0.14, 0.13, 16, true);
    for h in [0.2, 0.58, 2.52, 3.3, 4.2, 6.6, 8.8, 10.4, 11.8, 13.85] {
        b.add(&collar, &t.trim, at(h));
    }
    let coil = sculpt::armored_ring(0.65, 0.13, 0.07, 24, false);
    for i in 0..15 {
        b.add(&coil, if i % 3 == 0 { &a.beacon } else { &t.trim }, at(4.5 + i as f32 * 0.42));
    }
    for i in 0..4 {
        let q = Quat::from_rotation_y(FRAC_PI_2 * i as f32);
        let frame = Transform::from_translation(base).with_rotation(q);
        let local = |x, y, z| frame.mul_transform(Transform::from_xyz(x, y, z));
        b.add(&cage, &t.trim, local(0., 1.62, 0.65));
        b.add(&panel, &a.tower_panel, local(0., 1.62, 0.748));
        b.add(&block, &t.trim, local(0., 7.65, 0.9).with_scale(Vec3::new(0.24, 9.2, 0.24)));
        b.add(&block, &a.beacon, local(0., 6.5, 1.035).with_scale(Vec3::new(0.073, 5.6, 0.046)));
        b.add(&fin, &t.ceiling, local(0., 6.14, 1.05));
        for j in 0..4 {
            let y = 4.2 + 1.64 * j as f32;
            let from = base + q * Vec3::new(0., y, 0.92);
            let to = base + q * Vec3::new(0.92, y + 1.64, 0.);
            b.add(&block, &t.trim, beam(from, to, 0.12));
        }
    }

    // A large suspended induction ring frames the aerial. Sixteen struts
    // support the two rails, with four long, lit outrigger tips.
    let y = 9.85;
    for (r, w, dy, mat) in [
        (3.68, 0.19, 0., &t.trim),
        (3.75, 0.052, -0.17, &a.beacon),
        (3.42, 0.07, 0.36, &t.trim),
    ] {
        b.add(&sculpt::armored_ring(r, w, w, 48, true), mat, at(y + dy));
    }
    for i in 0..16 {
        let q = Quat::from_rotation_y(TAU * i as f32 / 16.);
        let at = |y, z| base + q * Vec3::new(0., y, z);
        b.add(&block, &t.trim, beam(at(y, 3.72), at(y + 0.36, 3.42), 0.1));
        if i % 4 == 0 {
            b.add(&block, &t.trim, beam(at(y, 0.42), at(y, 4.18), 0.32));
            b.add(&block, &t.trim, beam(at(y - 2.36, 0.86), at(y, 3.5), 0.18));
            b.add(&block, &a.strip, beam(at(y - 0.42, 4.05), at(y + 1.25, 4.05), 0.12));
        }
    }

    // The four collision pillars carry power cables. Derive their placement
    // from the grid so smaller arenas and the trial never inherit stray wires.
    for p in g.pillars.iter().skip(1) {
        let foot = Vec3::new(p.x, 0., p.y);
        if !g.is_roof_open(g.world_to_cell(foot)) {
            continue;
        }
        b.add(
            &sculpt::tapered_prism(8, 0.82, 0.55, 1.2, true),
            &t.trim,
            Transform::from_translation(foot + Vec3::Y * 9.68),
        );
        b.add(&collar, &a.strip, Transform::from_translation(foot + Vec3::Y * 9.5));
        let end = foot + Vec3::Y * 10.;
        let direction = (end - base).with_y(0.).normalize_or_zero();
        let start = base + Vec3::Y * y + direction * 3.65;
        for i in 0..2 {
            let d = end - start;
            let sag = Vec3::Y * (2.5 + i as f32 * 0.85);
            let wire = sculpt::curved_horn_sweep(0.072, 0.072, d / 3. - sag, d * 0.6667 - sag, d, 24, 6);
            b.add(&wire, &t.trim, Transform::from_translation(start));
        }
    }
}

/// One shared mesh for every jammer. The animated red core sits in the
/// negative space between the six broken tines, at the existing hit volume.
pub(crate) fn infection() -> Mesh {
    let mut b = MeshBatch::new();
    let mut place = |mesh: &Mesh, q: Quat, p: Vec3| b.append(mesh, &Transform::from_translation(q * p).with_rotation(q));
    place(&sculpt::tapered_prism(10, 0.54, 0.26, 2.0, true), Quat::IDENTITY, Vec3::Y);
    let bulb = sculpt::ridged_sphere(Vec3::new(0.56, 0.5, 0.56), 10, 16, 0.11, 7.0, false);
    place(&bulb, Quat::IDENTITY, Vec3::Y * 1.78);
    for i in 0..6 {
        let q = Quat::from_rotation_y(i as f32 * TAU / 6.);
        let long = i % 2 == 0;
        let root = sculpt::curved_horn_sweep(
            0.21,
            0.016,
            Vec3::new(0.1, -1.34, 0.22),
            Vec3::new(-0.4, -1.36, 0.42),
            Vec3::new(0.22, -1.37, if long { 1.61 } else { 1.06 }),
            10,
            7,
        );
        place(&root, q, Vec3::new(0., 1.39, 0.26));
        let claw = sculpt::curved_horn_sweep(
            0.226,
            0.018,
            Vec3::new(0.27, 0.56, 0.67),
            Vec3::new(0.27, 1.04, 0.2),
            Vec3::new(0.0, if long { 2.15 } else { 1.24 }, if long { 0.72 } else { 0.52 }),
            13,
            8,
        );
        place(&claw, q, Vec3::new(0., 1.76, 0.29));
        let rib = sculpt::curved_horn_sweep(
            0.12,
            0.08,
            Vec3::new(-0.18, 0.33, 0.46),
            Vec3::new(0.47, 0.73, 0.36),
            Vec3::new(0.32, 1.14, 0.0),
            9,
            7,
        );
        place(&rib, q, Vec3::new(0., 0.46, 0.32));
    }
    for i in 0..3 {
        let y = 0.56 + i as f32 * 0.29;
        let q = Quat::from_rotation_x(0.14 * (PI * i as f32).cos());
        place(&sculpt::armored_ring(0.47, 0.07, 0.045, 12, true), q, Vec3::Y * y);
    }
    b.build().expect("infected relay")
}
