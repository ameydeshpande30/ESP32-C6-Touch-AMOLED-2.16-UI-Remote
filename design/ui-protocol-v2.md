# Remote UI document v2 — design proposal

**Design only. Not implemented on the device or in the sender.** A user supplies
JSON; a future compatible renderer lays it out locally. Once that renderer and
its prebuilt fonts are installed, changing a screen requires no reflash.
There is no HTML, JavaScript, downloaded code, font download or asset runtime.
The existing v1 sender/device remain unchanged and reject these v2 documents.

## 1. Scope and evidence

Target: Waveshare ESP32-C6-Touch-AMOLED-2.16, logical 480 × 480 SH8601 QSPI
AMOLED, no PSRAM, 16 MB flash. Existing firmware uses ESP-IDF 6.1.1,
LVGL 9.6.1 and Waveshare Boards 0.4.1.

| Capability | Current v1 / physical-board evidence | Proposed first v2 |
| --- | --- | --- |
| Delivery | Authenticated passkey pairing; one bonded laptop; framed BLE | Same security, ownership and binary transport |
| Update | Full-screen replacement; application acknowledgement | Full-screen replacement only; acknowledgement after successful render |
| Composition | Absolute `text`, `rect`, `progress`; 24 widgets | Nested `column`, `row`, `text`, `spacer`, `rect`, `progress`; **24 total nodes including containers** |
| Text | Montserrat 12/16/20/24/32/40/48 (default 16); single-line ASCII | Selectable prebuilt sizes; bounded multiline ASCII |
| Input | Local swipe navigation; no remote touch events | No touch events, actions, links or event channel |
| Motion | Up to two pulsing rectangles; 128 × 128 finite or 64 × 64 continuous | Static by default; optional finite presets or explicitly opted-in continuous small-region pulse |
| Limits | 8192 bytes; 8 JSON nesting levels | 8192 bytes; 24 nodes; 4 node levels; 8 JSON nesting levels |
| Evidence | Native/host tests pass; sample applied twice; reported free heap 172844 / minimum 170524 bytes | No v2 implementation, resource qualification or on-device visual test |

Those heap numbers describe one existing sample, **not maximum-complexity
capacity or a v2 memory budget**. The README's static linker headroom is not a
runtime heap measurement. All v2 limits below are conservative starting
admission bounds, not measured hardware maxima.

## 2. Document and strict validation

[`ui-v2.schema.json`](ui-v2.schema.json) is a Draft 2020-12 schema.
[`agent-attention.json`](agent-attention.json) is the complete primary example.
This document defines the additional semantic checks JSON Schema cannot express.
Neither shape validation nor being under the limits guarantees device admission.

The only top-level fields, all required, are:

| Field | Contract |
| --- | --- |
| `version` | Integer `2`; independent of BLE frame version `1` |
| `theme` | Required `background`, `surface`, `text`, `muted`, `accent`, `font_size`; optional `background_end` |
| `root` | One `column` or `row`, explicit integer `width:480`, `height:480`; implicit origin (0,0) |

Theme colors are literal case-insensitive `#RRGGBB` only. `theme.font_size` is
one of **12, 16, 20, 24, 32, 40, 48**. Node color fields accept either that same
hex syntax or one of `$background`, `$surface`, `$text`, `$muted`, `$accent`.
These are fixed theme references, not interpolation or arbitrary variables.
No alpha, CSS names or expressions. Optional `theme.background_end` adds one
vertical gradient to the display clear: interpolate RGB channels linearly from
`background` on row 0 to `background_end` on row 479. Omit it for a flat fill.
`$background` still resolves to the solid top color; opaque root fills cover
the gradient. There is no `$background_end` node reference.

### Input and global checks (mandatory in both sender and renderer)

1. Accept exactly one UTF-8 JSON object, 1..8192 bytes **as transmitted**,
   including whitespace; no BOM, comments, trailing commas or trailing content
   other than JSON whitespace. Reject duplicate object keys before an ordinary
   map parser can discard them, comparing decoded keys (`"id"` equals
   `"\u0069d"`). Reject NaN and infinity. No string-to-number coercion.
2. Reject unknown properties at **every** object, including theme and leaves;
   reject unknown node types, unsupported document versions and invalid enums.
   JSON Schema `default` values are annotations; renderer/sender must implement
   the defaults below, not rely on validators to insert them.
3. Every node has a required unique `id` matching
   `[a-z][a-z0-9_-]{0,31}`. IDs are document-wide, case-sensitive diagnostic
   identities, not callbacks or persistent device objects. The same ID may be
   reused in another full replacement without implying reuse of state.
4. Count **all** nodes: root, containers, visible leaves and spacers, at most
   24. Node depth is at most 4, root counted as level 1. JSON container nesting
   counts every object and array, top-level object as 1, at most 8. A chain
   root → container → container → text reaches JSON depth 8.
   The schema caps each child array at 23; the global count/depth and ID
   uniqueness require a separate tree walk.
5. Check every requested font size/weight against the device profile, even a
   theme default unused by a particular text. Resolve colors, then measure
   text/layout using the selected firmware fonts. Check optional motion count,
   computed area, swept bounds and device/accessibility policy. Reject overflow
   or unavailable resources; never partially admit a document.

Integer fields mean mathematical JSON integers, within their specified ranges
(so `16.0` has the same value as `16`, but `16.5` does not). Booleans are not
numbers. A bounded parser must check raw depth and bytes before allocating an
unbounded DOM.

## 3. Nodes, fields and defaults

No fields exist beyond those listed here and in the schema. `id` and `type`
are always required. All measurements are integer logical pixels. A dimension
is an integer **1..480** or `"fill"`; there is no percentage, negative size,
fractional pixel, absolute positioning, margin, z-index or arbitrary style map.

| Type | Additional required fields | Optional fields and defaults |
| --- | --- | --- |
| `column`, `row` | `children` (0..23 nodes locally; global limit still 24) | `width`, `height`: content-sized; `padding:0`, `gap:0` (each 0..48); `align:"stretch"`; `justify:"start"`; `background`: transparent when absent; `color`: inherited; `radius:0` (0..32); `border_width:0` (0..4); `border_color:"$muted"` |
| `text` | `text`: 1..256 decoded ASCII characters | `width`, `height`: content-sized; `font_size`: theme value; `weight:400`; `color`: inherited; `align:"left"`; `max_lines:1` (1..8); `line_gap:0` (0..48) |
| `spacer` | — | `size`: omitted means flexible main-axis space; integer 0..480 means fixed main-axis space; no width/height or paint |
| `rect` | `height`, `color` | `width:"fill"`; `radius:0` (0..32); `border_width:0` (0..4); `border_color:"$muted"` |
| `progress` | `value`: integer 0..100 | `width:"fill"`; `height:8`; `color:"$accent"`; `track:"$surface"`; `radius:0` (0..32) |

`width` and `height`, when supplied on a type that accepts them, use the
dimension definition above. There is no `size` field except on `spacer`.
An empty container is valid; an empty root clears to the theme background.
No leaf accepts children, events, URLs or action identifiers.
Every paint-bearing node (`column`, `row`, `text`, `rect`, `progress`) also
accepts optional `motion`, specified below. It is absent by default; `spacer`
does not accept motion. Continuous pulse is restricted to `rect`, `column`
and `row`; direct text/progress motion remains finite only.

Container `color` sets inherited descendant text color; a text `color`
overrides it. Initial inherited color is `$text`. Only text color inherits;
font size comes directly from the theme, not a parent container. Container
background does not inherit. The display is first cleared to theme background,
then each container paints its own background/border followed by its children
in array order. `rect.color` is its fill; `progress.color` is its filled portion.
Borders are drawn inside the node box. `border_color` is inert when border
width is zero. Radius is clamped geometrically to half the smaller computed
box dimension, not treated as an unsupported feature.

### Layout: bounded stacks, not a browser

- `column` stacks top-to-bottom; `row` stacks left-to-right. There is one line,
  no wrapping of child nodes, scrolling, overlays or author-defined transforms
  outside the bounded optional motion presets. Outer width/height include
  border and padding. A container's content box is inset by
  `border_width + padding` on all sides. Its content size may be zero only if
  it contains no positive-sized children. Reject negative content sizes.
- Main axis means the stacking direction; cross axis means the other direction.
  `align` positions children across the cross axis: `start`, `center`, `end`,
  or `stretch`. Stretch affects only an omitted cross dimension; an explicit
  numeric dimension keeps its size. An explicit cross-axis `"fill"` always
  takes the available cross extent.
- An omitted dimension hugs measured content; for a container, sum child sizes
  plus gaps on the main axis and take the largest child on the cross axis,
  then add insets. Empty content contributes zero. Rect/progress have their
  explicit defaults from the table. Text uses actual font advances and line
  height, not `font_size` as an assumed glyph width or line height.
- Lay out with the finite available space from the 480 × 480 root. Resolve
  cross-axis bounds before text wrapping in columns. In a row, first reserve
  fixed and content-sized child widths (text initially uses unwrapped explicit
  lines), gaps and insets; then distribute remaining width to `"fill"` children.
  A content-sized row label that cannot fit is an error; give it a fixed or
  fill width to permit wrapping. In a column, measure child text heights after
  its available width is known, then distribute remaining main-axis space.
- An explicit main-axis `"fill"` and an unsized spacer share positive remaining
  main-axis space equally, after fixed/content children and minimum gaps.
  They have zero main-axis basis; if this leaves a non-spacer with zero pixels,
  reject. An auto-sized container cannot use its own main-axis fill children
  to determine that same main-axis size: reject such a circular layout; provide
  the container an explicit numeric or externally resolved fill size instead.
  Empty auto containers may occupy zero space.
- `gap` is the minimum spacing between adjacent children. After fill allocation,
  `justify` positions the group on the main axis: `start`, `center`, `end`,
  or `space_between` (distribute spare space between children **in addition**
  to gap; zero/one child behaves as start). Fill consumes spare space first.
  Split equal-space remainders by giving one extra pixel to the earliest child
  or gap; center offsets use floor(spare/2). No negative gaps or shrinking.
- Every computed child box and every glyph's measured ink must remain inside
  its allocated content box and the display. Reject overflow, never silently
  clip, ellipsize or drop text/children. Radius rounds painted surfaces; it does
  not introduce a second child mask. Authors must inset important content from
  rounded corners of the physical panel; the example uses 40 pixels.

### Text and real font availability

Only printable ASCII U+0020..U+007E and LF U+000A are allowed after JSON decoding.
No tabs, CR, other controls, Unicode symbols, emoji or markup. `\n` in JSON
encodes an explicit line break. Preserve text; wrap at ASCII spaces when
possible, consuming the break space; if a word cannot fit, break at a glyph
boundary. Consecutive explicit LFs create empty lines. No automatic uppercasing.
Text `align` means horizontal line alignment (`left`, `center`, `right`),
distinct from container cross-axis `align`. Text is top-aligned vertically.
Use font line height plus `line_gap` pixels **between** lines only, zero added letter spacing, kerning enabled when
present in the prebuilt font. Exceeding `max_lines`, available ink bounds or
an explicit height is `layout_overflow`; `max_lines` is not a truncation option.

The baseline proposed font family is **prebuilt Montserrat regular (400)** at
**[12, 16, 20, 24, 32, 40, 48]**. These are discrete rasterized bitmap resources,
not continuous sizes or a runtime font rasterizer. A future firmware build
must enable/link the matching LVGL `LV_FONT_MONTSERRAT_<size>` resources and map
the requested size to their real font pointers. This is a build requirement,
not something a JSON document can install. Flash cost and draw-memory effects
must be measured before calling this profile available.

Schema permits `weight:400` or `600`, but **600 is not part of the baseline
profile and must be rejected there**. It may be advertised only for actual
prebuilt Montserrat semibold size/weight pairs linked into that firmware;
standard regular fonts do not provide semibold. No synthetic bold, simulated
scaling or substituting 16 pixels for an unsupported size. Theme size is always
checked at weight 400. Text checks its effective size and requested weight.
The example uses regular fonts only; hierarchy comes from size and spacing.

## 4. Primary example: attention without fake interaction

The full example composes **6 nodes** from generic primitives, with a maximum
node depth of 4. It has no special-purpose notification widget:

1. A stationary, transparent 96 × 66 `signal` container centers a dark 64 × 64
   rounded `signal-icon` container. Two cream `#FFF5DC` `rect` children (8 × 28 stem,
   8 × 8 dot, gap 6) form an exclamation mark without an uploaded asset.
2. `headline`: “AGENT / NEEDS YOU” at size 48, explicitly two lines, with a
   40-pixel gap after the icon wrapper and 26 extra pixels between lines.
   At a 52-pixel line height the icon starts at y=123 and line centers are
   y=254 and 332. Everything is centered horizontally.
3. Only the 64 × 64 backplate cycles from dark ink to cobalt `#2349C4`
   and back once per 1800 ms, with the explicit
   `repeat:"until_replaced"` choice. The title and 96 × 66 wrapper never move
   or animate. This requires the optional continuous-pulse capability.

The final author-selected attention screen intentionally has **no approval
header, file count, task detail or laptop footer**. It is a glanceable generic
signal to check the agent, not a claim that approval is the specific cause.
Detailed action/reason remains on the laptop, outside this display document.
IDs such as `body`, `request-title` and `footer` are not protocol requirements;
authors may add them in other compositions. Nothing on the screen is a touch
target, and tapping does nothing.

The background is solid coral **#F19689** to avoid RGB565 banding, with dark
**#321B20** text/icon. The whole surface
communicates attention before the user reads; the huge title carries meaning
without requiring a tiny badge or busy dashboard. Centered content, 40-pixel
insets and a limited type scale remove competing status labels, cards, counters
and branding. `surface` and `accent` remain ordinary theme roles but are unused here.
No shadows, glows or uploaded icons are required.

Green is appropriate for a separately authored success screen with an explicit
“Done”/“All clear” message, never color alone. A calm waiting screen can use a
dark background and a short readiness message. These are choices of ordinary
theme/text values, not special states or new protocol node types. A waiting
clock is conditional on a trustworthy time source; see the time-authority note
below. Nothing in this design establishes new v1 firmware capability.

The HTML preview animates a ready light beside the stationary waiting message,
a small activity bar during progress and a single icon pulse on completion.
It uses system fonts; it is a visual approximation,
not a pixel-exact font/layout oracle or evidence of v2 running on hardware.

### Readability on a 2.16-inch display

Assuming the advertised diagonal describes the square active area, its side
is approximately `2.16 × 25.4 / sqrt(2) = 38.8 mm`; this is a geometric estimate,
not a measured panel specification. At 480 pixels per side, a 40-pixel nominal
font size spans about 3.2 mm, 48 about 3.9 mm, 20 about 1.6 mm and 12 about
1.0 mm. These are nominal font sizes, **not actual glyph/cap heights**.
The screen is physically small even when a browser shows it at 480 CSS pixels.

Use 40/48 for the high-priority message, 20/24 for a short task/reason, and
12/16 only for secondary identity/metadata or close inspection. The notification
must remain understandable from its headline without reading small labels.
The primary example chooses 48 and deliberately short
two-line wording; it does not promise every message fits at 48.
Font size is adjustable in JSON per text node and
through the theme default, but increasing it requires remeasuring/reflowing the
whole document; overflow is an error, not permission to shrink it back.
Desk distance, eyesight, panel brightness, glare and actual fonts require a
physical legibility check. A scaled desk-view mockup is illustrative: browser
CSS pixels and even CSS millimeters cannot guarantee the real display size
without calibrating the monitor.

### Waiting clock: time authority is a separate capability

The v1 sender already syncs laptop-local time for the firmware's own clock
before screen transfers. The proposed v2 document carries display text, not time synchronization,
an RTC setting or an executable clock binding. A future host may deliberately
render a timestamp as ordinary text from a known authority, but it is a static
snapshot and must not be presented as a live clock. A usable waiting clock
requires an explicit future policy for trusted host time, UTC/time zone,
monotonic advancement, drift, expiry, disconnect and reboot. Pairing alone
does not establish that the laptop's clock is accurate, and this proposal
does not assume the board has a valid battery-backed RTC.

Until that capability is designed and verified, prefer “Ready when / you are.”
with honest connection status. Do not invent the current time, silently trust
an unset RTC, or show a ticking demo time as device truth. If a placeholder is
desired, label `--:--` clearly as unset and say “Connect to set time”; that
instruction must not imply a time-setting protocol already exists.

### Optional motion: finite or explicitly continuous

Device motion remains **disabled by default**. The primary example now contains
the author's explicit choice of continuous attention, rather than a static
default document. It requires a profile advertising continuous pulse on small
containers. For the static variant, deliberately omit `signal-icon.motion`
before validation/transmission; never silently strip unsupported motion.

The same three required fields retain existing finite repeats:

```json
{"motion":{"preset":"pulse","duration_ms":1400,"repeat":3}}
```

Continuous opt-in uses a distinct string, not an overloaded zero or boolean:

```json
{"motion":{"preset":"pulse","duration_ms":1800,"repeat":"until_replaced","color_end":"#2349C4"}}
```

| Mode | `preset` | `duration_ms` per cycle | `repeat` | Allowed node types |
| --- | --- | --- | --- | --- |
| Finite (unchanged) | `pulse` or `rise` | Integer 120..2000 | Integer 1..3 total iterations, not extra repetitions | `column`, `row`, `text`, `rect`, `progress` |
| Explicit continuous | `pulse` only | Integer 1000..2000 | Exactly `"until_replaced"` | `rect`, `column`, `row` only, with the entire painted subtree within 64 × 64 |

Reject `repeat:0`, `true`, `"forever"`, missing fields, continuous `rise`,
direct continuous text/progress, unknown fields and modes. No expressions,
supplied keyframes, scripts, arbitrary styles, flash presets or text shake.
At most **two motion-bearing nodes** are allowed globally, including a mixture
of finite/continuous motion. An animated node must not contain another animated
node. The JSON Schema enforces the mode/type structure; count, availability
and measured geometry are additional mandatory runtime checks.

The fixed proposed device presets are:

- **pulse:** optional `color_end` (literal `#RRGGBB`, pulse only) interpolates
  a rect fill or explicit container background to that color and back in equal
  linear halves. Children and borders stay fully opaque and unchanged. Reject
  color pulses on other nodes or containers without a fill.
  Without `color_end`, use normal intensity → 70% → normal, in
  equal linear halves. Modulate resolved painted RGB channels toward the theme
  background, including a container's descendants, without changing geometry,
  blinking to zero, or creating a whole-subtree opacity layer. The computed
  node box must be at most **64 × 64 pixels** (area at most 4096 pixels).
- **rise:** translate the already-laid-out node from **8 pixels below** its
  resting position to that position, linearly over the iteration; no fade,
  scaling or layout reflow. On repetition it restarts at +8; finish at rest.
  The swept box must have width at most **416**, height at most **136**
  (including the 8-pixel travel), and area at most **57600 pixels** (one quarter
  of the display). This accommodates a shallow context card, not a screen.

These are conservative **design admission caps**, not measured animation
capacity or a promise of smoothness. Measure computed boxes after layout,
including container descendants, border and translation; do not infer area
from an optional JSON width/height. For both presets, painted/swept bounds
must remain inside the parent content box and display, and may not intersect
siblings' resting or swept boxes. Allow travel only in reserved free space;
otherwise reject `motion_bounds`. Motion does not expand layout dimensions
or relax ordinary overflow checks. Whole-screen effects and offscreen
compositing buffers are not part of this proposal.

The example pulses the 64 × 64 `signal-icon` background, not its 96 × 66 `signal`
wrapper and not its text. A pulse on the wrapper is `motion_bounds`. A finite
variant changes only `repeat` to `3`; a static variant omits the whole motion
property. All remain 6 nodes, depth 4. These are authoring choices, **not patch
messages**: transmit a newly validated full document.
The browser may approximate the appearance with CSS rather than claiming
pixel-exact equivalence with the proposed embedded presets.

### Continuous lifetime and bounded work

Continuous duration is indefinite **in time, not in allocated work or memory**.
Reserve at most two fixed animation-state records and one shared bounded-cadence
timer before commit. Update phase from monotonic elapsed time modulo the cycle;
do not enqueue future cycles, recursively restart/create animation handles,
append callbacks or accumulate missed frames. The proposed refresh ceiling is
20 updates/second; it is an admission ceiling, not a measured frame-rate promise.
At most two pulse dirty rectangles of 4096 pixels each may be active (8192
pixels total); container descendants must fit inside their one dirty region.
No offscreen opacity layer, full-screen effect, growing queue or per-cycle
scene allocation. Renderer/driver dirty-region merging and transient draw
allocations must be qualified; a large merged rectangle must not bypass the
small-region work budget. Static geometry/fonts never reflow during pulse.

Run the accepted continuous pulse until another screen is successfully applied;
a rejected/incomplete replacement does not stop it. BLE disconnect alone keeps
the current scene and its accepted pulse running. Cancel and release its state
on successful replacement, reboot or shutdown. While a trusted pairing screen
is visible, pause drawing the remote pulse; on restoring the same remote scene,
resume from monotonic phase with the same bounded state, not queued replays.
Finite motion is not automatically replayed on reconnect/revalidation; a trusted
pairing interruption cancels it rather than restarting its iterations.

A profile must explicitly advertise enabled presets, supported repeat modes,
continuous node types, these limits (or stricter ones), and accessibility policy.
A finite-only device rejects `"until_replaced"`; an enabled rect-only profile
rejects continuous container pulse. This allows the independently implemented
v1 rect-only extension to share the repeat string without implying a v2 layout
engine or identical rendering. The present matrix does not claim that extension
is qualified. Disabled/unsupported motion rejects the whole document with
`unsupported_motion`, never a silent finite/static substitution.

An enabled device must provide a local/operator reduced-motion policy. When
that policy is active, or the host explicitly requests its static variant,
render the final resting appearance without scheduling animation. This is a
declared accessibility policy, not capability fallback: the sender must know
and disclose it before sending, not assume a motion-rejecting device accepts
the same document. Browser `prefers-reduced-motion: reduce` takes priority over
play/replay controls; show the resting state and explain the suppression.
Browser play/replay is local UI only, not a BLE action or document patch.

On a future enabled renderer, acknowledge application once the resting scene
is valid and animation scheduling has succeeded; never wait for continuous
motion to finish, or for up to six seconds of finite iterations. Start only
after successful commit and follow the lifetime rules above.
An animation scheduler allocation failure before acknowledgement rejects with
render/allocation and retains the old scene. A later scheduling/draw failure
cancels motion, records a runtime fault and restores the already validated
resting scene as a safety response, not an unsupported-feature fallback.
It cannot retroactively revoke `applied`; detailed remote fault reporting
remains deferred. LVGL implementation, frame pacing, memory cost
and performance are **unverified**; no BLE frame-rate promise is made.

Other generic compositions can reuse these exact nodes. For example, the
following **child fragments** are schema-shaped nodes, not standalone screens:

```json
{"type":"progress","id":"build-progress","height":8,"value":65,"color":"$accent","track":"$surface","radius":4}
```

```json
{"type":"rect","id":"divider","height":1,"color":"$muted"}
```

```json
{"type":"spacer","id":"breathing-room","size":12}
```

## 5. Application transaction and errors

Processing order: bounded raw parse → closed-schema validation → global/
capability checks → measured layout → candidate allocation/draw preparation →
commit/first refresh → applied status. Keep the prior valid scene and its
resources until the candidate has successfully rendered; dispose of the
candidate on failure, restore/redraw the prior scene if refresh was attempted.
Allocation/draw failures are failures, not permission to simplify the document.
Pairing's trusted passkey screen must not be overwritten by a remote commit;
reject as busy rather than queueing an unexpected screen for later.

This is **logical atomic replacement/rollback**, not a promise of a tear-free
physical panel scan or zero transient pixels after a failed first refresh.
The current display path loads the candidate before checking draw failures.
Proving stronger visual atomicity would require driver/buffer work and memory
qualification; this design does not assume a second full framebuffer. Never
acknowledge success merely because parsing or a GATT write succeeded.

No persistence/replay: disconnect drops incomplete transfers but keeps the
current screen in RAM; reboot returns to the trusted waiting/pairing UI.
The sender does not automatically retry after an ambiguous commit timeout.

Host-side validation returns a stable code, RFC 6901 JSON Pointer and concise
message; include `node_id` when available. Examples:

```json
{"code":"unsupported_font","path":"/root/children/1/children/0/font_size","node_id":"headline","message":"Size 36 is not available; supported: 12,16,20,24,32,40,48"}
```

```json
{"code":"duplicate_id","path":"/root/children/2/id","node_id":"hero","message":"ID already used at /root/children/1/id"}
```

Codes: `malformed_json`, `duplicate_key`, `unsupported_version`,
`unknown_property`, `schema`, `limit`, `duplicate_id`, `unsupported_font`,
`layout_overflow`, `layout_cycle`, `unsupported_motion`, `motion_bounds`,
`render_resource`, `busy`.
For malformed JSON before a reliable pointer exists, use `path:""` and a
zero-based UTF-8 `byte_offset`; duplicate-key errors identify the second key
and offset. For a missing property, point to its expected location. Global
byte/node/depth limits use `limit` (first offending node if known, otherwise
root `""`). When several errors exist, report the first in the processing order
above; walk node children in array order. Off-enum font sizes are normalized
to `unsupported_font` rather than an opaque `oneOf` error.

**These diagnostic objects are a proposed local validation API, not extra
bytes in the BLE status.** The unchanged status can only return coarse codes:
malformed raw JSON/duplicate keys → `5` schema; document shape, version, IDs,
fonts, layout/cycle, motion capability/bounds → `5` schema; admission limits
(including motion node count) → `4` limit; candidate
allocation/draw → `6` render/allocation; pairing busy → `2` busy. Existing
transport malformed/order/timeout/auth/cancel codes remain unchanged. A remote
rejection alone has no JSON Pointer; the sender must not invent one. Precise
remote-only layout/allocation diagnostics require future diagnostic transport,
which is deferred.

## 6. BLE continuity, capabilities and fallback

Keep the existing service/RX/status UUIDs and authenticated access requirements.
Every binary frame still starts with **transport version 1**, uses the same
8-byte header, nonzero transfer ID, little-endian fields, maximum 12-byte DATA
payload and maximum 20-byte total frame. BEGIN length is still 1..8192.
BEGIN → ordered offset DATA with per-frame backpressure → COMMIT, or ABORT;
one active transfer, approximately 10-second inactivity expiry, disconnect
discard, and the existing 12-byte read/notify status all remain unchanged.
Reserved status bytes remain zero. Subscribe before BEGIN, correlate status
with ID and received count, and require matching `applied` after COMMIT.
No new frame opcode, GATT characteristic or touch channel is proposed.

Only the document's JSON `version` changes to 2. Existing
`sender/src/lib.rs::frames` calls v1-only validation before framing, so current
sender software cannot transmit this example; transport compatibility alone
does not make it v2-capable.

### Capability knowledge without inventing a discovery protocol

Before attempting v2, the host must have a trusted profile for the installed
firmware (for example metadata shipped with that exact build, deliberately
selected by the operator). The current BLE status does **not** expose
capabilities. Dynamic capability discovery is deferred; do not overload its
reserved bytes or probe by pretending a rejected screen was supported.
A proposed baseline profile's relevant contents would be:

```json
{
  "transport_version": 1,
  "document_versions": [1, 2],
  "display": {"width": 480, "height": 480},
  "limits": {"document_bytes": 8192, "nodes": 24, "node_depth": 4, "json_depth": 8},
  "fonts": {"12": [400], "16": [400], "20": [400], "24": [400], "32": [400], "40": [400], "48": [400]},
  "text": "ascii_lf",
  "node_types": ["column", "row", "text", "spacer", "rect", "progress"],
  "updates": "replace",
  "events": false,
  "motion": {"enabled": false, "presets": [], "repeat_modes": [], "continuous_node_types": [], "max_nodes": 0, "reduced_motion": true}
}
```

This is illustrative build metadata, **not a fourth deliverable/schema,
not accepted screen JSON, not the current board's advertised capability, and
not proof a build with all these fonts fits**. Include exact firmware identity
in any real distributed profile. A v2 implementation must support the defined
node/layout/color semantics; optional font pairs, motion capabilities and stricter
measured resource bounds vary by profile. Admission always uses the stricter device
limits. A future profile claiming `[1,2]` must actually retain a v1 parser;
v1 support is not implied by implementing v2.

Fallback is explicit:

- Unknown profile or v1-only device: do not send v2; explain the incompatibility.
  Continue showing the previous valid screen.
- Unsupported font size/weight, type, text repertoire, motion, or insufficient budget:
  reject the whole document. No nearest-size font, dropped node, missing glyph,
  automatic compacting, silent truncation or hidden conversion to v1.
- An application may offer a separately authored, validated v1 screen or a
  deliberately smaller v2 design **only when the author/operator chooses it**.
  That is a new document/transfer with its own outcome, not a renderer fallback.
- Losing an acknowledgement after COMMIT leaves outcome uncertain; inspect/read
  status and follow existing recovery behavior, not an automatic resend.

## 7. Migration and qualification notes

This is a new document model, not an additive flag to v1. A later renderer and
sender release would need explicit version dispatch and matching validation.
Keep existing v1 behavior unchanged for v1 documents; reject mixed v1 `widgets`
and v2 `root`. Migration is an authoring decision: group absolute widgets into
rows/columns, assign unique IDs, map colors into theme roles and choose actual
available fonts. There is no lossless general absolute-to-stack converter.
No source, SDK configuration or firmware font flags are changed by this design.

Measure runtime costs before increasing any bound or advertising this profile:

- Compare cold boot, connected-idle and steady active-screen free heap,
  minimum free heap and largest allocatable block, including relevant
  ESP-IDF/LVGL allocator regions. Flash availability does not imply RAM capacity.
- Capture peaks while the 8192-byte transfer buffer, parser/document storage,
  old scene, candidate scene, font data/cache and transient draw/driver tasks
  coexist. Include temporary validation text/layout storage.
- Exercise different 24-node trees, depth 4, long 256-character strings,
  size 48 multiline glyphs, repeated alternating replacements, rounded/bordered
  surfaces and worst accepted layouts. Not every combination under structural
  limits must fit: measured layout/resource rejection still applies.
- Force allocation failure and invalid/incomplete/disconnected/expired transfers;
  verify the old scene remains recoverable and no false `applied` is returned.
  Check pairing overlay protection, ambiguous COMMIT recovery, repeated-update
  fragmentation and leaks. Measure latency and sustained refresh behavior.
- Validate the attention example with actual font metrics, on-panel corner
  visibility, readable contrast and desk-distance legibility. An HTML mockup
  cannot validate those. Record font flash growth and runtime headroom on the
  exact release build; retain measured reserve rather than naming a larger cap
  from a single successful sample.
- Before enabling motion, measure the worst allowed two-node swept regions,
  RGB modulation/redraw cost, scheduling allocations and BLE responsiveness
  during finite iterations and a long continuous soak. Check fixed animation
  state, bounded dirty regions, stable largest free block/heap and no accumulating
  timers, callbacks or draw allocations. Verify reduced-motion enforcement, cancellation
  on replacement/pairing, and failure recovery without full-screen opacity layers.

Deferred: patches/diffs, data binding, touch/actions, asset/icon/image upload,
runtime fonts, Unicode/shaping, general-purpose animation/keyframes, scrolling, HTML/JS execution,
remote capability/error-detail negotiation and persistence. None is needed for
the first attractive, generic, full-screen JSON composition contract.
