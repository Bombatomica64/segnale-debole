//! Station 07. Four metres per tile. The deck carries the long sightlines,
//! the walls carry the wear. Keep the fine work in the albedo and mip it.
use crate::assets_gen::{Canvas, GameAssets, hash_noise};
use crate::level::LevelGrid;
use crate::mesh_batch::MaterialBatches;
use bevy::image::{ImageAddressMode, ImageSampler};
use bevy::prelude::*;

type Rgb = [u8; 3];
fn scale(c: Rgb, k: f32) -> Rgb {
    c.map(|v| (v as f32 * k).clamp(0., 255.) as u8)
}

fn plate(x: i32, y: i32, w: i32, h: i32, bevel: i32) -> i32 {
    let a = x.min(w - 1 - x);
    let b = y.min(h - 1 - y);
    a.min(b).min(a + b - bevel)
}

// Recessed hex fastener with a dark slot and a single sunward lip.
fn bolt(x: i32, y: i32, c: Rgb) -> Rgb {
    match x * x + y * y {
        0..=4 if y == 0 => [24, 26, 28],
        0..=5 => {
            if y < 0 {
                [192, 183, 165]
            } else {
                [101, 107, 105]
            }
        }
        6..=11 => [26, 29, 31],
        12..=16 if y > 0 => [151, 152, 145],
        _ => c,
    }
}

fn enamel(x: i32, y: i32, grain: f32, rust: f32) -> Rgb {
    let kind = (x / 256) + 2 * (y / 256);
    let (x, y) = (x % 256, y % 256);
    let u = x.min(255 - x);
    let v = y.min(255 - y);
    let d = plate(x - 6, y - 5, 244, 246, 14);
    let mut c = match d {
        ..=0 => [35, 41, 46],
        1..=2 if y > 128 => [86, 94, 99],
        1..=2 => [170, 171, 161],
        3..=4 => [94, 105, 109],
        _ => [129, 137, 135],
    };
    if u < 3 || v < 2 {
        c = [15, 21, 26];
    }
    if d > 4 {
        // Undercoat, chipped stripe and an inset service hatch.
        if (147..=218).contains(&y) {
            c = [55, 76, 87];
        }
        if (144..=151).contains(&y) || (156..159).contains(&y) {
            c = if grain + rust * 0.35 > 0.32 {
                [212, 103, 42]
            } else {
                [117, 110, 96]
            };
        }
        let seam = plate(x - 24, y - 31, 208, 96, 16);
        c = match seam {
            0..=2 => [37, 43, 47],
            3 if y < 72 => [193, 191, 172],
            4.. if y < 40 => [92, 105, 107],
            4.. => [107, 120, 125],
            _ => c,
        };
        if kind == 1 || kind == 2 {
            // Alternating solid pressure doors and narrow observation slits.
            if seam >= 4 {
                c = if kind == 1 { [112, 124, 125] } else { [66, 77, 85] };
                let rib = (x + (y - 78).abs() / 2) % 66;
                if kind == 1 && (14..24).contains(&rib) {
                    c = if rib == 14 { [163, 164, 151] } else { [77, 91, 94] };
                }
                if kind == 2 && u > 46 && (51..99).contains(&y) {
                    c = match y {
                        51..=56 => [12, 17, 25],
                        57..=60 => [128, 155, 151],
                        61..=86 => [25, 45, 59],
                        _ => [37, 57, 69],
                    };
                    if u < 66 || (115..120).contains(&u) {
                        c = [20, 26, 31];
                    }
                }
            }
        } else if (47..105).contains(&y) && (47..209).contains(&x) && x.min(255 - x) + (y - 47).min(104 - y) > 52 {
            c = match (y - 47) % 10 {
                0..=1 => [144, 150, 143],
                2..=4 => [65, 77, 85],
                5..=7 => [21, 29, 35],
                _ => [42, 51, 59],
            };
        }
        if (170..=190).contains(&y) && (28..77).contains(&x) {
            c = if (x + y / 2) % 16 < 8 { [205, 175, 102] } else { [32, 40, 44] };
        }
        if (174..=181).contains(&y) && (173..222).contains(&x) && (x % 5 != 0) {
            c = [149, 162, 154];
        }
        if (206..=212).contains(&y) && u < 91 && u > 26 {
            c = [27, 35, 41];
        }
        c = bolt(u - 17, v - 17, c);
        c = bolt(u - 17, y - 135, c);
    }
    if rust + grain * 0.22 > 0.94 && (d < 8 || v < 38) {
        c = [129, 71, 41];
    }
    scale(c, 0.82 + rust * 0.22 + (grain - 0.5) * 0.18)
}

fn deck(x: i32, y: i32, grain: f32, rust: f32) -> Rgb {
    let u = x.min(255 - x);
    let v = y.min(255 - y);
    let mut c = match plate(x - 4, y - 4, 248, 248, 14) {
        ..=0 => [31, 37, 44],
        1..=2 if y > 128 => [59, 68, 72],
        1..=2 => [149, 156, 151],
        _ => [91, 103, 109],
    };
    if (12..=28).contains(&u) && (30..=225).contains(&y) {
        c = match y % 8 {
            0 => [132, 141, 137],
            1..=3 => [62, 73, 80],
            _ => [22, 30, 36],
        };
    }
    if (35..38).contains(&u) && v > 19 {
        c = [139, 129, 103];
    }
    if u > 40 && v > 9 {
        let d = plate(x - 42, y - 10, 172, 236, 14);
        if d <= 3 {
            c = match d {
                0..=1 => [43, 52, 60],
                2 => [132, 143, 147],
                _ => c,
            };
        }
        if d > 3 {
            c = [101, 112, 118];
            // Scuffed, flush nonslip ribs along the ends of the deck panel.
            if v < 45 && u > 62 && (x + v / 2) % 9 < 2 {
                c = [76, 85, 90];
            }
            c = bolt(u - 54, v - 22, c);
        }
    }
    if u > 88 && (9..=14).contains(&v) {
        c = [49, 54, 57];
    }
    scale(c, 0.8 + rust * 0.30 + (grain - 0.5) * 0.15)
}

fn tile(size: u32, draw: fn(i32, i32, f32, f32) -> Rgb) -> Image {
    let mut c = Canvas::new(size);
    c.fill_with(|x, y| {
        let stain = hash_noise(x / 8, y / 8, 802) * 0.35 + hash_noise(x / 2, y / 2, 777) * 0.30 + hash_noise(x / 17, y / 22, 321) * 0.35;
        draw(x as i32, y as i32, hash_noise(x, y, 94), stain)
    });
    let mut img = crate::enemy_meshes::rgba_to_uv_image_mipmapped(&c.data, size, size, false).expect("station tile");
    if let ImageSampler::Descriptor(ref mut d) = img.sampler {
        d.address_mode_u = ImageAddressMode::Repeat;
        d.address_mode_v = ImageAddressMode::Repeat;
    }
    img
}

// Periodic, wind-scoured basalt. Long bands carry the shape at a distance.
// Sparse chipped stones keep detail just underfoot without sparkling on the move.
fn basalt(x: i32, y: i32, grain: f32, rust: f32) -> Rgb {
    let u = (x as f32 + 0.5) * std::f32::consts::TAU / 256.;
    let v = (y as f32 + 0.5) * std::f32::consts::TAU / 256.;
    let bed = (v * 3. + u + (2. * u).sin() + 0.45 * (5. * v - u).sin()).sin();
    let ridge = (v * 13. + u * 4. + bed * 3. + (u * 6.).sin()).sin();
    let mut c = [139, 80, 57];
    let chip = hash_noise((x / 8) as u32, (y / 8) as u32, 17);
    if chip > 0.86 {
        let r = ((x % 8) - 4).abs() + ((y % 8) - 4).abs();
        if r <= (chip * 20.) as i32 - 16 {
            c = if y % 8 <= 2 { [179, 126, 91] } else { [74, 49, 42] };
        }
    }
    scale(c, 0.73 + 0.11 * bed + 0.045 * ridge + 0.25 * rust + 0.26 * grain)
}

pub(crate) struct Surfaces {
    pub basalt: Handle<Image>,
    pub bulkhead: Handle<Image>,
    pub deck: Handle<Image>,
}

impl Surfaces {
    pub fn new(images: &mut Assets<Image>) -> Self {
        Self {
            basalt: images.add(tile(256, basalt)),
            bulkhead: images.add(tile(512, enamel)),
            deck: images.add(tile(256, deck)),
        }
    }
}

// Orange ceramic identification plate. The large stencil is legible from
// both the ramp and the far side of the atrium.
fn badge(x: i32, y: i32, grain: f32, rust: f32) -> Rgb {
    let edge = plate(x - 4, y - 4, 248, 248, 23);
    let mut c = match edge {
        ..=0 => [22, 33, 40],
        1..=4 => [173, 170, 151],
        _ => [204, 70, 19],
    };
    let ink = [252, 234, 184];
    if edge > 9 {
        let u = x + (y - 128) / 9;
        let zero = plate(u - 35, y - 55, 85, 128, 12) >= 0 && plate(u - 57, y - 76, 41, 86, 6) < 0;
        let seven =
            (133..221).contains(&u) && ((55..77).contains(&y) || ((77..183).contains(&y) && (199..221).contains(&(u + (y - 77) / 2))));
        if (zero || seven) && !(107..111).contains(&y) {
            c = ink;
        }
        if (203..216).contains(&y) && (31..225).contains(&x) {
            c = if (x + y) % 23 < 10 { [41, 38, 33] } else { ink };
        }
        if (25..33).contains(&y) && (32..225).contains(&x) && (x < 158 || x % 14 < 9) {
            c = ink;
        }
        if grain + rust * 0.3 < 0.09 {
            c = [92, 87, 75];
        }
        c = bolt(x.min(255 - x) - 22, y.min(255 - y) - 22, c);
    }
    scale(c, 0.84 + 0.18 * rust + grain * 0.08)
}

pub(crate) fn sign_material(images: &mut Assets<Image>) -> StandardMaterial {
    let tex = images.add(tile(256, badge));
    StandardMaterial {
        base_color_texture: Some(tex.clone()),
        emissive_texture: Some(tex),
        emissive: LinearRgba::rgb(0.42, 0.4, 0.35),
        ..default()
    }
}

// The same machinery is visible end-on over the launch lane and in profile
// on the upper wall bays. All pieces join the existing static material batches.
fn sector_bay(
    b: &mut MaterialBatches,
    theme: &crate::assets_gen::ThemeMaterials,
    frame: Transform,
    block: &Mesh,
    drum: &Mesh,
    pane: &Mesh,
) {
    use crate::assets_gen::FloorTheme::*;
    let steel = &theme.trim;
    let light = &theme.accent_emissive;
    let mut part = |mesh: &Mesh, mat: &Handle<StandardMaterial>, p: Vec3, size: Vec3, tilt: f32| {
        b.add(
            mesh,
            mat,
            frame.mul_transform(
                Transform::from_translation(p)
                    .with_rotation(Quat::from_rotation_z(tilt))
                    .with_scale(size),
            ),
        );
    };
    let v = Vec3::new;
    match theme.theme {
        RustBunker => (),
        ToxicCoolant => {
            // Twin pressure vessels, bright inspection windows, end flanges.
            for x in [-0.46, 0.46] {
                part(drum, steel, v(x, 0., 0.), v(0.42, 2.1, 0.42), 0.);
                // Only the front aperture emits. Leave the sides and caps steel.
                part(pane, light, v(x, 0., 0.425), v(0.50, 1.44, 1.), 0.);
                for y in [-0.8, 0., 0.8] {
                    part(drum, steel, v(x, y, 0.), v(0.50, 0.16, 0.50), 0.);
                }
                for dx in [-0.24, 0.24] {
                    part(block, steel, v(x + dx, 0., 0.37), v(0.10, 1.66, 0.10), 0.);
                }
            }
        }
        CryoRelay => {
            // Staggered heat exchanger blades with a luminous leading edge.
            for i in -3i32..=3 {
                let h = 2.45 - i.abs() as f32 * 0.36;
                let x = i as f32 * 0.31;
                part(block, steel, v(x, 1. - h / 2., 0.), v(0.24, h, 0.72), 0.);
                part(
                    pane,
                    light,
                    v(x, 0.85 - h / 2., 0.37),
                    v(0.092, h - 0.37, 0.04),
                    0.,
                );
                part(
                    block,
                    &theme.lamp,
                    v(x, 1. - h, 0.),
                    v(0.21, 0.07, 0.68),
                    0.,
                );
            }
        }
        MagmaFoundry => {
            part(block, steel, v(0., 0., 0.), v(2.14, 2., 0.71), 0.);
            part(pane, light, v(0., 0., 0.36), v(1.86, 1.78, 0.06), 0.);
            for i in -3..=3 {
                let y = i as f32 * 0.26;
                for s in [-1., 1.] {
                    part(
                        block,
                        steel,
                        v(s * 0.46, y, 0.46),
                        v(0.99, 0.15, 0.17),
                        s * 0.28,
                    );
                }
            }
        }
        ObsidianCore => {
            for s in [-1., 1.] {
                for y in [-1., 1.] {
                    part(
                        block,
                        steel,
                        v(s * 0.53, y * 0.53, 0.),
                        v(0.32, 1.61, 0.69),
                        s * y * std::f32::consts::FRAC_PI_4,
                    );
                    part(
                        pane,
                        light,
                        v(s * 0.53, y * 0.53, 0.36),
                        v(0.068, 1.54, 0.05),
                        s * y * std::f32::consts::FRAC_PI_4,
                    );
                }
            }
            part(
                block,
                light,
                Vec3::ZERO,
                Vec3::splat(0.54),
                std::f32::consts::FRAC_PI_4,
            );
        }
    }
}

pub(crate) fn fit_out(g: &LevelGrid, a: &GameAssets, b: &mut MaterialBatches) {
    let theme = a.theme_for_floor(g.floor);
    let block = Mesh::from(Cuboid::default());
    let drum = crate::sculpt::tapered_prism(12, 1., 1., 1., true);
    let sign = Mesh::from(Rectangle::new(1.0, 1.0));
    let rib = crate::sculpt::beveled_box(Vec3::new(0.48, 2.4, 0.52), 0.065);
    // Bulkhead brackets sit high above the props. Paired running lights at
    // ankle height mark the width of a passage through a turn.
    for f in crate::architecture::wall_faces(g) {
        let fr = f.frame(0.);
        let into_wall = Vec3::new(f.side.x as f32, 0.0, f.side.y as f32);
        let not_back = |n: Vec3| n.dot(into_wall) < 0.5;
        let at = |x, y, z| fr.mul_transform(Transform::from_xyz(x, y, z));
        let open = g.is_roof_open(f.cell);
        let id = f.cell.x * 7 + f.cell.y * 11 + f.side.x;
        if id % 2 == 0 || open {
            let y = if open { 8.12 } else { 4.65 };
            b.batch(&theme.trim).append_filtered(
                &block,
                &at(0., y, 0.12).with_scale(Vec3::new(3.96, 0.57, 0.26)),
                not_back,
            );
            b.batch(&a.strip).append_filtered(
                &block,
                &at(0., y - 0.09, 0.263).with_scale(Vec3::new(2.94, 0.085, 0.05)),
                not_back,
            );
            for side in [-1., 1.] {
                b.add(
                    &sign,
                    &theme.accent_emissive,
                    at(side * 1.72, 0.36, 0.125).with_scale(Vec3::new(0.35, 0.065, 1.0)),
                );
                b.batch(&theme.trim).append_filtered(
                    &block,
                    &at(side * 1.27, y, 0.28).with_scale(Vec3::new(0.085, 0.61, 0.09)),
                    not_back,
                );
            }
        }
        if (id % 4 == 1 || open)
            && matches!(
                g.cell(f.cell),
                crate::level::Cell::Floor { height: 0.0 } | crate::level::Cell::AtriumFloor
            )
        {
            let y = if open { 9.7 } else { 5.83 };
            let mut brace = at(-1.65, y, 0.6);
            brace.rotation *= Quat::from_rotation_x(0.47);
            let brace_back = -(brace.rotation * Vec3::Z);
            b.batch(&theme.trim).append_filtered(&rib, &brace, |n| n.dot(brace_back) < 0.7);
            brace.translation += brace.rotation * Vec3::Z * 0.26;
            b.batch(&theme.lamp).append_filtered(
                &block,
                &brace.with_scale(Vec3::new(0.11, 1.68, 0.035)),
                |n| n.dot(brace_back) < 0.5,
            );
        }
        if id % 8 == 2
            && (open || matches!(g.cell(f.cell), crate::level::Cell::Floor { height: 0. }))
        {
            sector_bay(
                b,
                theme,
                at(0., if open { 5.4 } else { 5.84 }, 0.12),
                &block,
                &drum,
                &sign,
            );
        }
        if id % 8 == 3 || (open && id % 4 == 1) {
            let y = if open { 5.1 } else { 4.45 };
            let w = if open { 3.15 } else { 1.86 };
            b.batch(&theme.trim).append_filtered(
                &block,
                &at(0., y, 0.105).with_scale(Vec3::new(w + 0.16, w + 0.16, 0.22)),
                not_back,
            );
            b.add(&sign, &a.badge, at(0., y, 0.23).with_scale(Vec3::splat(w)));
        }
    }

    // Only the generated launch lane has the guaranteed two-cell clearance.
    if g.spawn != IVec2::ONE || g.rooms.is_empty() {
        return;
    }
    let forward = Quat::from_rotation_y(g.spawn_yaw) * Vec3::NEG_Z;
    let centre = g.spawn_world() + Vec3::new(forward.z, 0., forward.x) * 2.;
    let fr = Transform::from_translation(centre).with_rotation(Quat::from_rotation_y(g.spawn_yaw));
    let at = |x, y, z| fr.mul_transform(Transform::from_xyz(x, y, z));
    let lintel = crate::sculpt::beveled_box(Vec3::new(8.0, 1.1, 0.92), 0.12);
    for z in [-9., -21.] {
        use crate::assets_gen::FloorTheme;
        if theme.theme != FloorTheme::RustBunker {
            b.add(&lintel, &theme.trim, at(0., 6.71, z));
            for s in [-1., 1.] {
                sector_bay(b, theme, at(s * 2.83, 5.63, z + 0.18), &block, &drum, &sign);
            }
            match theme.theme {
                FloorTheme::ToxicCoolant => {
                    for y in [5.47, 6.35] {
                        for (x, w, r, mat) in [
                            (0., 4.06, 0.285, &theme.trim),
                            (-0.88, 0.76, 0.295, &theme.accent_emissive),
                            (0.88, 0.76, 0.295, &theme.accent_emissive),
                            (0., 0.22, 0.36, &theme.ceiling),
                            (-1.38, 0.18, 0.36, &theme.ceiling),
                            (1.38, 0.18, 0.36, &theme.ceiling),
                        ] {
                            let mut pipe = at(x, y, z + 0.5);
                            pipe.rotation *= Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
                            b.add(&drum, mat, pipe.with_scale(Vec3::new(r, w, r)));
                        }
                    }
                }
                FloorTheme::CryoRelay => {
                    sector_bay(b, theme, at(0., 6.17, z + 0.42), &block, &drum, &sign);
                }
                FloorTheme::MagmaFoundry | FloorTheme::ObsidianCore => {
                    for s in [-1., 1.] {
                        let mut strut = at(s * 1.03, 5.91, z + 0.47);
                        strut.rotation *= Quat::from_rotation_z(s * 0.48);
                        b.add(
                            &block,
                            &theme.trim,
                            strut.with_scale(Vec3::new(2.42, 0.57, 0.44)),
                        );
                        strut.translation += fr.rotation * Vec3::Z * 0.23;
                        b.add(
                            &block,
                            &theme.accent_emissive,
                            strut.with_scale(Vec3::new(2.32, 0.14, 0.04)),
                        );
                    }
                }
                FloorTheme::RustBunker => unreachable!(),
            }
            continue;
        }
        b.add(&lintel, &theme.trim, at(0., 6.38, z));
        b.add(
            &block,
            &theme.ceiling,
            at(0., 6.32, z + 0.45).with_scale(Vec3::new(6.7, 0.82, 0.09)),
        );
        b.add(
            &sign,
            &a.badge,
            at(0., 6.29, z + 0.53).with_scale(Vec3::splat(1.01)),
        );
        for side in [-1., 1.] {
            b.add(
                &block,
                &theme.trim,
                at(side * 2.92, 7.01, z).with_scale(Vec3::new(0.44, 0.55, 0.64)),
            );
            let mut bracket = at(side * 3.23, 5.51, z);
            bracket.rotation *= Quat::from_rotation_z(side * 0.80);
            b.add(&rib, &theme.trim, bracket);
            bracket.translation += bracket.rotation * Vec3::Z * 0.265;
            b.add(
                &block,
                &theme.accent_emissive,
                bracket.with_scale(Vec3::new(0.22, 1.8, 0.04)),
            );
            b.add(
                &block,
                &a.strip,
                at(side * 1.87, 6.2, z + 0.53).with_scale(Vec3::new(2.34, 0.13, 0.08)),
            );
            b.add(
                &block,
                &theme.lamp,
                at(side * 1.87, 5.8, z).with_scale(Vec3::new(2.34, 0.065, 0.38)),
            );
        }
    }
    for side in [-1., 1.] {
        b.add(
            &block,
            &theme.trim,
            at(side * 3.4, 0.006, -13.).with_scale(Vec3::new(0.38, 0.012, 29.8)),
        );
        for i in 0..15 {
            b.add(
                &block,
                &theme.accent_emissive,
                at(side * 3.4, 0.016, 1. - i as f32 * 2.).with_scale(Vec3::new(0.11, 0.008, 1.22)),
            );
        }
    }
}

// Cuboid's default UVs turn the end walls sideways. Project every vertical
// face with V down, preserving Bevy's mapping on the horizontal faces.
pub(crate) fn block(offset: f32) -> Mesh {
    use bevy::mesh::VertexAttributeValues::Float32x3;
    let size = crate::level::CELL_SIZE;
    let mut m = Mesh::from(Cuboid::new(size, 1., size));
    let Some(Float32x3(p)) = m.attribute(Mesh::ATTRIBUTE_POSITION) else {
        unreachable!()
    };
    let Some(Float32x3(n)) = m.attribute(Mesh::ATTRIBUTE_NORMAL) else {
        unreachable!()
    };
    let uv: Vec<_> = p
        .iter()
        .zip(n)
        .map(|(&[x, y, z], &[nx, ny, nz])| {
            if ny.abs() > 0.5 {
                [0.5 + x / size, 0.5 + z / size]
            } else {
                [offset + 0.5 + (nz * x - nx * z) / size, 0.5 - y]
            }
        })
        .collect();
    m.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
    m
}
