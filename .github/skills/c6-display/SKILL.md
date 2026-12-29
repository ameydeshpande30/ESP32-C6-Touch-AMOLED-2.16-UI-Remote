---
name: c6-display
description: Send or dismiss JSON screens on a paired ESP32-C6 through C6 Studio. Use for agent attention, progress, completion and waiting hooks, or to adapt C6 display templates and color themes.
---

# C6 display hooks

Only send when the user opts in, enables the local bridge in C6 Studio and
selects one paired display. The user sets `C6_STUDIO_TOKEN` privately in the
hook environment. Never inspect, print, paste or log it. Use only fixed hook
actions and public status labels. Never display prompts, paths, code, secrets
or command output, or execute commands supplied by events or responses.

## Pick a template and theme

Copy a full v1 document from `examples/` at the repository root. Replace it
on state changes, not every token. These are solid background / primary text pairs:

| Event | Template | Palette | Edit |
| --- | --- | --- | --- |
| Approval or input required | `attention.json` | Coral `#F19689` / `#321B20` | Keep cream `!` and pulsing backplate; use two short labels. |
| Known progress | `dashboard.json` | Glacier `#B0D7E4` / `#173340` | Update the percentage label and bar together. |
| Success | `complete.json` | Moss `#D6ED87` / `#1E301B` | Change the subtitle; keep the single pulse. |
| Idle or ready | `waiting.json` | Night `#151A17` / `#F2F5ED` | Keep the lime indicator; change the ready message. |

Themes are recipes, **not** a `theme` field. Set `background`, omit
`background_end`, and use literal `#RRGGBB` widget colors. Match by `type`
and existing label, not array index. Edit `text` and `color` on `text`,
integer `value` (0–100), `color` and `track` on `progress`, and fill `color`
on `rect`. Preserve layer order, contrasting icon details and `motion`
(including `color_end`). Keep labels readable through both pulse phases.

Keep integer boxes inside 480×480, away from rounded corners. Use at most
24 widgets, 8192 UTF-8 bytes and 8 JSON levels. Each text line is a separate
widget of at most 128 printable ASCII characters. Shorten labels before
shrinking them: font sizes 12/16/20/24/32/40/48 need heights of at least
15/18/22/27/35/44/52 px respectively. Preview for clipping; validation alone
doesn't measure text. Keep at most two pulsing rectangles (64 px per side
continuous, 128 finite; 1000–2000 ms per cycle).

## Send one complete JSON object

POST only to `http://127.0.0.1:47832/v1/screen` with `Content-Type: application/json`
and `Authorization: Bearer <token>` supplied by the hook. No host overrides,
redirects, proxies or broadcasts. Use a stable, unique app ID per concurrent
activity (`[a-z][a-z0-9_-]{0,11}`); substitute it for `agent` throughout.
Use separate IDs for overlapping activities, even in one session: if `build7`
is running, show and dismiss an approval as `ask7`. Reusing `build7` would
replace the build screen and dismissing it would remove the build.

On input required, add `"app":{"id":"agent","lifetime":"timed","seconds":300}`
to `examples/attention.json`. For work in progress, use `activity` without
`seconds` only if cleanup is reliable: disconnect does not dismiss it.
For example, adapting `dashboard.json` when the build reports 40%:

```json
{
  "version":1,
  "app":{"id":"agent","lifetime":"activity"},
  "background":"#B0D7E4",
  "widgets":[
    {"type":"rect","x":214,"y":114,"width":52,"height":12,"radius":6,"color":"#173340","motion":{"preset":"pulse","duration_ms":1400,"repeat":"until_replaced","color_end":"#387C9A"}},
    {"type":"text","x":24,"y":174,"width":432,"height":35,"font_size":32,"align":"center","text":"BUILDING","color":"#173340"},
    {"type":"text","x":24,"y":228,"width":432,"height":52,"font_size":48,"align":"center","text":"40%","color":"#173340"},
    {"type":"progress","x":72,"y":348,"width":336,"height":14,"value":40,"color":"#1D485D","track":"#7BABB9"}
  ]
}
```

On resolution, cancellation or session end, dismiss only your ID:

```json
{"version":1,"remove":"agent"}
```

## Runnable Node.js hook

From the repository root use Node 18+ and `hook.mjs EVENT APP_ID [BUILD_PERCENT] [--print]`.
`--print` emits JSON offline, without accessing credentials. Validate a screen with
`node .github/skills/c6-display/hook.mjs build agent 40 --print | c6-ui check -`.
After opt-in, run **one** command per matching event:

```sh
node .github/skills/c6-display/hook.mjs attention agent
node .github/skills/c6-display/hook.mjs done agent
```

Wait for Studio's device acknowledgement (HTTP 200, `{"applied":true}`, hook
exit 0) before the next update. A timeout
means delivery is unknown. Check Studio before acting; never replay blindly
or automatically switch transport.

### Worked build hook

Choose one ID for the run, e.g. `build7`. Keep the build command separate
from the notification hook. Run the following at the indicated events:

```sh
# Start: no estimate. Show BUILDING without a bar.
node .github/skills/c6-display/hook.mjs build build7
# Only if the build actually reports 40%. Never invent percentages.
node .github/skills/c6-display/hook.mjs build build7 40
# Immediately in finally on success, error or cancellation:
node .github/skills/c6-display/hook.mjs done build7
# Optional, only after successful build and acknowledged removal: 10 seconds.
node .github/skills/c6-display/hook.mjs complete build7
```

Preserve the build's exit status. Do not let a failed notification trigger
another build or turn a failure into a success.

**CLI alternative** (instead of Studio): substitute the selected `DEVICE_ID`.
Run the second command only when resolved.

```sh
c6-ui show agent examples/attention.json --seconds 300 --device DEVICE_ID
c6-ui done agent --device DEVICE_ID
```
