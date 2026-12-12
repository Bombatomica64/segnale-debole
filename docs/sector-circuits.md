# Sector circuits

The first four uploads offer a short detour for a sector-specific benefit. The green station starts west of the mast. After a successful use it goes dark for seven seconds, then moves east, north, south and back west. Its centre sits just beyond the fastest upload radius. Clip the inner edge to keep the speed bonus. The icon faces the player.

| Sector | Landmark | Effect during SOS |
| --- | --- | --- |
| Rust Bunker | Braced steel lintels | Repair up to 12 armor. Full armor leaves the pad live. |
| Toxic Coolant | Paired pressure vessels | Clear Ping, Overload and Spoof cooldowns. Signal requirements still apply. |
| Cryo Relay | Banks of hanging fins | Stun living non-boss demons within 12 m for 2.5 seconds. Wait for a crowd before crossing. |
| Magma Foundry | Slatted furnace vents | Refresh dash and gain two seconds of invulnerability. Use it to cross a crowded lane. |
| Obsidian Core | Diamond frames | Green domes intercept incoming enemy projectiles. Enemies can enter them and attack from inside. |

## Reading the arena

The Carrier starts without cover for the player. When the first pair of pylons rises, the west and east lanes gain domes. Shattering that shield moves cover north and south. The second shield powers west and south. Overdrive leaves just the eastern dome. Player movement and outgoing fire pass through every dome.

| First shield, west lane | Phase II, north lane |
| --- | --- |
| ![West dome](station-07/refuge.jpg) | ![North dome](station-07/phase-two.jpg) |

## Sector views

| Approach | Active station |
| --- | --- |
| ![Coolant](station-07/sector-2.jpg) | ![Coolant pad](station-07/pad-2.jpg) |
| ![Cryo](station-07/sector-3.jpg) | ![Cryo pad](station-07/pad-3.jpg) |
| ![Foundry](station-07/sector-4.jpg) | ![Foundry pad](station-07/pad-4.jpg) |

## Backfeed playtest

The quiet prompt shows stored charges. CATCH NOW appears when Ping is ready and at least one enemy projectile is in range with a clear line of sight. A successful catch spends one charge. The cue does not predict whether a projectile will hit.

![Backfeed timing cue](station-07/catch.jpg)

For a human playtest, run seed 1234 twice with the same input device. Break a jammer before starting SOS. On the first run, leave the timing cue unexplained and record whether the player catches a volley. On the second, explain Ping and record early casts, late casts, successful catches and armor gained. Check whether the player notices the cue while tracking the Carrier. Use those observations before changing the 12 m radius or the armor reward.

The [capture commands](station-07.md#reproducing-the-checks) reproduce the staged views on the desktop build. Enemy positions vary. The shield-only tour breaks both pylons to show the change of cover.
