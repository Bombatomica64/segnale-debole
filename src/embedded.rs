//! Runtime masters from the Starglade worktree. Keep the same data in desktop,
//! wasm and Android builds, independent of the working directory.
use crate::{enemies::EnemyKind, weapons::Weapon};

pub(crate) type Model = (&'static [u8], &'static [u8], &'static [u8]);

macro_rules! model {
    ($path:literal) => {
        (
            include_bytes!(concat!("../assets/", $path, ".smesh")),
            include_bytes!(concat!("../assets/", $path, "_albedo.png")),
            include_bytes!(concat!("../assets/", $path, "_emissive.png")),
        )
    };
}

pub(crate) fn enemy(kind: EnemyKind) -> Model {
    match kind {
        EnemyKind::Imp => model!("enemies/imp"),
        EnemyKind::Cacodemon => model!("enemies/cacodemon"),
        EnemyKind::JammerFiend => model!("enemies/jammer_fiend"),
        EnemyKind::HellBaron => model!("enemies/hell_baron"),
        EnemyKind::PhaseStalker => model!("enemies/phase_stalker"),
        EnemyKind::RelaySniper => model!("enemies/relay_sniper"),
        EnemyKind::CarrierDaemon => model!("enemies/carrier_daemon"),
    }
}

pub(crate) fn viewmodel(w: Weapon) -> Model {
    match w {
        Weapon::Shotgun => model!("weapons/shotgun"),
        Weapon::Plasma => model!("weapons/plasma"),
        Weapon::Rocket => model!("weapons/rocket"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enemy_meshes::{decode_smesh, decode_texture_rgba};

    #[test]
    fn shipped_cast_has_rigs_and_matching_texture_pairs() {
        for (model, rigged) in EnemyKind::ALL
            .into_iter()
            .map(|k| (enemy(k), true))
            .chain(Weapon::ALL.into_iter().map(|w| (viewmodel(w), false)))
        {
            let (mesh, albedo, glow) = model;
            let (_, _, rig) = decode_smesh(mesh).expect("shipped mesh");
            assert_eq!(rig.is_some(), rigged);
            for png in [albedo, glow] {
                assert!(
                    decode_texture_rgba(png)
                        .expect("shipped texture")
                        .0
                        .is_power_of_two()
                );
            }
        }
    }
}
