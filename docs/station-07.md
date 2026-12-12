# Station 07 · design review

Played the native build at `33c5077` with the ten Starglade overrides, seed 1234. The phone in one hand and a big silhouette in the other sell the premise in a second. Speed carries through corners beautifully. Keep the wide lanes, the freedom to leave the ring during upload and the seven distinct enemy roles.

The first decision is weak. The handset reads NO LOCK, Ping is unavailable and both exits look like the same strip of rust. The noisy grate shimmers in motion. A twelve-second briefing competes with the first encounter. Jammers offer local supplies, but sprinting past them is too easy a choice. At the tower a floating hoop crosses the fight at head height. The Carrier tracks through its tell and the flat sky leaves the mast looking like a prop on a test map.

**Direction.** Make the player a runner repairing a broken relay under an eclipse. Read a few metres of emergency guidance in the dark, choose whether to raid a live jammer, then spend stolen power in the rush. Use cool light for the station, amber for emergency guidance, mint for a live link and hot red for interference. Let rock, steel and long silhouettes show the scale of the place.

## Priority order

1. Ship the existing sculpted cast in a normal build. Clear the central sightline and give the opening bay a distinctive shape, quieter metal surfaces, directional light and readable exits.
2. Build the exterior and uplink as a destination. Frame a moving fight against distant ridges and a luminous sky. Put the signal boundary on the ground.
3. Give Ping a short offline trace, preserve the longer Sub-GHz route and turn fixed jammers into a tactical choice. Spend recovered power to turn a close volley into a reprieve during SOS.
4. Give the Carrier a committed aim point. Make the wind-up, dodge opportunity and impact agree. Check the fight, UI, all sectors, the normal extraction loop and the existing challenge modes in-engine.

## Playing the revision

Ping with the right mouse button, LT or the touch plate. At zero bars follow the amber chevrons, or use Missed Call if installed. With a signal the standard scan and Sub-GHz route still work. In Time Trial the offline trace targets the next gate.

Each destroyed fixed jammer banks one Backfeed charge for this floor, up to three. During SOS, Ping when an enemy volley is within 12 m and in line of sight. The intercepted shots restore five armor each, up to 25 per activation. A miss costs cooldown and keeps the charge. The Phone Punch parry still rewards facing and returning a shot at close range.

The Carrier plants when it starts charging. Gold shows the five lanes of the fan, cyan shows the radial wave. Move after the lock. Both patterns fire in Overdrive. Breaking a shield cancels any pending volley.

## Native comparison

Seed 1234 on Linux with software Vulkan. The original build used the local Starglade overrides. The revision uses the embedded cast and the updated poses from the parent branch. These are staged scene checks. The autonomous playtest drives a separate run through the menu, a jammer, SOS, the store and Floor 2.

| Original | Station 07 |
| --- | --- |
| ![Airlock before](station-07/old-spawn.jpg) | ![Offline trace](station-07/trace.jpg) |
| ![Original mast](station-07/old-tower.jpg) | ![Eclipse and relay](station-07/tower.jpg) |
| ![Original jammer](station-07/old-jammer.jpg) | ![Infected relay](station-07/jammer.jpg) |
| ![Original shield phase](station-07/old-boss.jpg) | ![Carrier winding up](station-07/windup.jpg) |

## Reading the Carrier's shield

The old beams crossed the Carrier's face during its wind-up. Each crystal now sends a pulse to the edge of the field. The first pylon to fall takes its beam and some of the cyan cells with it. The violet rim stays closed until the last pylon falls. The Carrier still absorbs all damage while either pylon is up.

| Exposed crystal | One pylon left |
| --- | --- |
| ![Crystal and transmitter](station-07/pylon.jpg) | ![Weakened field](station-07/last-pylon.jpg) |

## Reproducing the checks

Set one capture variable per desktop launch. The directories receive unedited PNGs. The bot also writes a JSON report. Use a display or Xvfb.

```sh
cargo build --locked --bin segnale_debole
export SEGNALE_LEADERBOARD_OFFLINE=1 SEGNALE_WINDOW_SIZE=1280x720
SEGNALE_SHOTS=/tmp/station target/debug/segnale_debole
SEGNALE_SHIELD_SHOTS=/tmp/shield target/debug/segnale_debole
SEGNALE_MODEL_SHOTS=/tmp/cast target/debug/segnale_debole
SEGNALE_TRIAL_SHOTS=/tmp/trials target/debug/segnale_debole
SEGNALE_TOUCH_SHOTS=/tmp/touch target/debug/segnale_debole
SEGNALE_BOT_TEST=/tmp/run SEGNALE_BOT_DT=0.075 target/debug/segnale_debole
```

The seven enemy and three viewmodel masters came from the local Starglade checkout. Each uses an SMH mesh, albedo and emissive PNG. Render builds embed them through `src/embedded.rs`. Headless ECS tests use procedural rigs and a separate test decodes every embedded asset. Desktop override directories still work. The sky can be rebaked on CPU with `uv run tools/assets/horizon.py`. The remaining station art is generated in Rust at startup or floor build.
