//! A paired app grants one passive effect, regardless of either app's rank.
use crate::{apps::PhoneApps, player::Player, state::UpgradeId, style::StyleSource};
use UpgradeId::*;

struct Link {
    pair: [UpgradeId; 2],
    name: &'static str,
    effect: &'static str,
    trigger: fn(&mut Player, &mut PhoneApps, Kill),
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Kill {
    pub source: StyleSource,
    pub marked: bool,
    pub speed: f32,
    pub bars: u8,
    pub overflow: f32,
}

const LINKS: [Link; 6] = [
    Link {
        pair: [AirplaneModePhase, DopplerOverdrive],
        name: "SLIPSTREAM",
        effect: "Kill at 12+ m/s to refresh dash",
        trigger: |p, _, k| {
            if k.speed >= 12.0 {
                p.dash_cooldown = 0.0;
            }
        },
    },
    Link {
        pair: [EmpOvercharge, PacketSniffer],
        name: "ECHO",
        effect: "Marked kills cut EMP cooldown by 3s",
        trigger: |_, apps, k| {
            if k.marked {
                apps.overload_cooldown = (apps.overload_cooldown - 3.0).max(0.0);
            }
        },
    },
    Link {
        pair: [FirewallDaemon, SignalSiphon],
        name: "OVERFLOW",
        effect: "Siphon overheal becomes armor",
        trigger: |p, _, k| p.armor = (p.armor + k.overflow).min(p.max_armor),
    },
    Link {
        pair: [BlastThrusters, HighCapacityCell],
        name: "AIR MAIL",
        effect: "Airborne mortar kills refund a rocket",
        trigger: |p, _, k| {
            if !p.grounded && k.source == StyleSource::Rocket {
                p.ammo_rockets = (p.ammo_rockets + 1).min(p.max_rockets);
            }
        },
    },
    Link {
        pair: [DualSimBarrels, FiveGOverclock],
        name: "HOT SWAP",
        effect: "4+ bars: shotgun kills refund a shell",
        trigger: |p, _, k| {
            if k.bars >= 4 && k.source == StyleSource::Shotgun {
                p.ammo_shells = (p.ammo_shells + 1).min(p.max_shells);
            }
        },
    },
    Link {
        pair: [CopperAntenna, SubGhzPenetration],
        name: "GHOST NET",
        effect: "Kills at 0-2 bars refresh Ping",
        trigger: |_, apps, k| {
            if k.bars <= 2 {
                apps.ping_cooldown = 0.0;
            }
        },
    },
];

pub(crate) fn preview(id: UpgradeId, owned: &[UpgradeId]) -> Option<(&'static str, &'static str)> {
    LINKS
        .iter()
        .find(|l| {
            l.pair.contains(&id) && !owned.contains(&id) && l.pair.iter().any(|u| owned.contains(u))
        })
        .map(|l| (l.name, l.effect))
}

pub(crate) fn on_kill(owned: &[UpgradeId], p: &mut Player, apps: &mut PhoneApps, kill: Kill) {
    for link in &LINKS {
        if link.pair.iter().all(|u| owned.contains(u)) {
            (link.trigger)(p, apps, kill);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_are_symmetric_and_do_not_repeat_on_rank_up() {
        for link in &LINKS {
            let [a, b] = link.pair;
            assert_eq!(preview(a, &[b]), Some((link.name, link.effect)));
            assert_eq!(preview(b, &[a]), preview(a, &[b]));
            assert_eq!(preview(a, &[a, b]), None);
            assert_eq!(preview(a, &[a]), None);
        }
    }

    #[test]
    fn kill_rewards_obey_movement_signal_and_capacity() {
        let mut p = Player {
            dash_cooldown: 1.0,
            armor: 9.0,
            max_armor: 10.0,
            grounded: false,
            ammo_rockets: 1,
            ammo_shells: 2,
            ..Default::default()
        };
        let mut apps = PhoneApps {
            overload_cooldown: 5.0,
            ping_cooldown: 4.0,
            ..Default::default()
        };
        let mut owned = LINKS.iter().map(|l| l.pair[0]).collect::<Vec<_>>();
        let kill = Kill {
            source: StyleSource::Rocket,
            marked: true,
            speed: 12.0,
            bars: 2,
            overflow: 6.0,
        };
        on_kill(&owned, &mut p, &mut apps, kill);
        assert_eq!(
            (
                p.dash_cooldown,
                p.armor,
                p.ammo_rockets,
                apps.overload_cooldown,
                apps.ping_cooldown
            ),
            (1.0, 9.0, 1, 5.0, 4.0)
        );
        owned.extend(LINKS.iter().flat_map(|l| l.pair));
        on_kill(&owned, &mut p, &mut apps, kill);
        assert_eq!(
            (
                p.dash_cooldown,
                p.armor,
                p.ammo_rockets,
                apps.overload_cooldown,
                apps.ping_cooldown
            ),
            (0.0, 10.0, 2, 2.0, 0.0)
        );
        on_kill(
            &owned,
            &mut p,
            &mut apps,
            Kill {
                source: StyleSource::Shotgun,
                bars: 4,
                ..kill
            },
        );
        assert_eq!((p.ammo_shells, apps.overload_cooldown), (3, 0.0));
    }
}
