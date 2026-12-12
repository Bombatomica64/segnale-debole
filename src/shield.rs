//! The dual of an icosphere gives us a closed field of hexagonal cells
//! (and twelve pentagons), with no UV seam or pole singularity.
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;

pub(crate) fn field(damaged: bool) -> Mesh {
    let source = Sphere::new(1.0).mesh().ico(2).expect("shield lattice");
    let Some(VertexAttributeValues::Float32x3(points)) = source.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        unreachable!()
    };
    let mut cells = vec![Vec::new(); points.len()];
    let indices: Vec<_> = source.indices().unwrap().iter().collect();
    for &[a, b, c] in indices.as_chunks::<3>().0 {
        let corner =
            (Vec3::from(points[a]) + Vec3::from(points[b]) + Vec3::from(points[c])).normalize();
        for i in [a, b, c] {
            cells[i].push(corner);
        }
    }

    let mut positions = Vec::new();
    let mut colors = Vec::new();
    let mut faces = Vec::new();
    // The local Z axis faces the player. Keep the centre optically clear,
    // with an ice-blue line and a wider cobalt falloff at grazing angles.
    for (i, mut corners) in cells.into_iter().enumerate() {
        // The second circuit keeps the perimeter intact but loses patches
        // of interior cells when the first pylon dies.
        let n = Vec3::from(points[i]);
        if damaged && n.z.abs() > 0.56 && crate::assets_gen::hash_noise(i as u32, 1, 23) < 0.5 {
            continue;
        }
        let (u, v) = n.any_orthonormal_pair();
        corners.sort_by(|a, b| {
            let angle = |p: &Vec3| p.dot(v).atan2(p.dot(u));
            angle(a).total_cmp(&angle(b))
        });
        let start = positions.len() as u32;
        let count = corners.len() as u32;
        let gain = 0.72 + 0.28 * crate::assets_gen::hash_noise(i as u32, 0, 7);
        let edge = if damaged {
            [1.25, 0.56, 2.8]
        } else {
            [0.15, 1.8, 2.8]
        };
        positions.push(n.to_array());
        colors.push([0.06, 0.34, 1.65, 0.012 + 0.22 * (1.0 - n.z.abs()).powi(3)]);
        for (row, t) in [0.62, 0.82, 1.0].into_iter().enumerate() {
            for (j, corner) in corners.iter().enumerate() {
                let p = n.lerp(*corner, t).normalize();
                let rim = (1.0 - p.z.abs()).powi(2);
                let a = gain
                    * match row {
                        0 => 0.01 + 0.30 * rim,
                        1 => 0.022 + 0.52 * rim,
                        _ => 0.16 + 1.35 * rim,
                    };
                positions.push(p.to_array());
                colors.push(if row == 2 {
                    [edge[0], edge[1], edge[2], a]
                } else {
                    [0.08, 0.46, 1.65, a]
                });
                let k = start + 1 + row as u32 * count;
                let x = k + j as u32;
                let y = k + (j as u32 + 1) % count;
                if row == 0 {
                    faces.extend([start, x, y]);
                } else {
                    faces.extend([x - count, x, y, x - count, y, y - count]);
                }
            }
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, positions.clone())
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(faces))
}

/// Refracted bands inside each of the crystal's five-sided splinters.
/// The same UVs drive the blue inlays on the pedestal and crown.
pub(crate) fn crystal() -> Image {
    let mut tile = crate::assets_gen::Canvas::new(128);
    tile.fill_with(|x, y| {
        let u = (x as f32 + 0.5) * 5.0 / 128.0;
        let v = (y as f32 + 0.5) / 128.0;
        let edge = (u.fract() - 0.5).abs();
        let seam = (v - 0.5).abs();
        let light = [0.21, 0.65, 0.34, 0.72, 0.42][u as usize];
        let streak = (u + v * 0.3).fract();
        let k = light * (0.32 + seam) + 0.22 * streak + 0.55 * (2. * edge).powi(6);
        if edge > 0.46 || seam > 0.47 {
            [182, 246, 255]
        } else {
            [(k * 45.) as u8, (k * 220.) as u8, (95. + k * 175.) as u8]
        }
    });
    crate::enemy_meshes::rgba_to_uv_image_mipmapped(&tile.data, 128, 128, true).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shield_cells_face_outward_and_lose_panels_on_first_break() {
        let intact = field(false);
        let damaged = field(true);
        assert!(damaged.count_vertices() < intact.count_vertices());
        for mesh in [intact, damaged] {
            let Some(VertexAttributeValues::Float32x3(p)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!()
            };
            let indices: Vec<_> = mesh.indices().unwrap().iter().collect();
            for tri in indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| Vec3::from(p[i]));
                assert!((b - a).cross(c - a).dot(a) > 0.0);
            }
        }
    }
}
