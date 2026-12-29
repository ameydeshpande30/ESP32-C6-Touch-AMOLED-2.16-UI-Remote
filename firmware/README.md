# ESP32-C6 remote display firmware

ESP-IDF **6.1.1**, LVGL **9.6.1**, Waveshare Boards **0.4.1**;
vendor display helper/notice in `vendor/`. These exact releases exist upstream.
The helper pins board manager 0.7.6 and LVGL adapter 0.6.4. Do not substitute
versions to work around dependency errors.
The pinned IDF/GCC 15 combination emits an array-bounds warning in NimBLE's
unreachable multi-bond sorting branch when configured for one bond. CMake
downgrades this warning from error for that SDK source file only; it does not
raise the bond limit or modify the SDK. Vendor LVGL attribute warnings receive
the vendor example's targeted compatibility flag.

## Build (no hardware needed)

Activate an ESP-IDF 6.1.1 environment, then:

```sh
cd firmware
idf.py set-target esp32c6
idf.py reconfigure
export IDF_EXTRA_ACTIONS_PATH="$PWD/managed_components/espressif__esp_board_manager"
idf.py bmgr -b esp32_c6_touch_amoled_2_16
idf.py build
```

`reconfigure` downloads managed dependencies; `IDF_EXTRA_ACTIONS_PATH` registers
board manager's `bmgr` command. Board manager generates startup files/configuration;
the vendor display dependency starts the board's power controller and display.
Do not replace this with generic panel wiring. A locally installed toolchain,
if present, is under `.tools/esp-idf`; activate it with:

```sh
export IDF_TOOLS_PATH="$PWD/.tools/idf-tools"
. .tools/esp-idf/export.sh
```

Do not flash until the exact board/port is confirmed and the factory firmware
is backed up. This project neither flashes automatically nor erases NVS.

## Native checks

From the repository root (requires CMake, Clang, Git and network on first run):

```sh
cmake -S firmware/tests -B firmware/build-native -DCMAKE_BUILD_TYPE=Debug -DCMAKE_CXX_COMPILER=clang++
cmake --build firmware/build-native -j 4
ctest --test-dir firmware/build-native --output-on-failure
```

Tests fetch cJSON **1.7.19** explicitly for native use; firmware uses the matching
`espressif/cjson` managed component (IDF 6 moved it out of the SDK tree).
Tests include ASan/UBSan, failed allocation, transfer lifecycle, typography,
strict optional-field validation, finite pulse arithmetic, and the shared
dashboard, attention and waiting examples. No ESP-IDF, USB or Bluetooth is needed.

With the pinned managed LVGL already available, also exercise the production
draw callback against a headless 480×480 RGB565 display with a 20-line buffer:

```sh
cmake -S firmware/tests -B firmware/build-native -DREMOTE_UI_DISPLAY_TESTS=ON
cmake --build firmware/build-native -j 4
ctest --test-dir firmware/build-native --output-on-failure
python3 firmware/tools/capture.py --self-test
```

These tests measure actual label widths/line heights and verify that drawn ink
stays inside widget boxes. `Agyp` at 40/48px is compared against a taller box to
ensure descenders are intact; the old em-height boxes reproduce 127/143 missing
ink pixels respectively. The normal native suite remains independent of LVGL.

## Operation and security

Advertises `C6-Remote-UI`, service
`6e400001-b5a3-f393-e0a9-e50e24dcca9e`; RX ends in `0002`, status in `0003`.
Use BLE writes **with response** and wait for application status after every
frame. The protocol is documented in the root README and implemented in
`core/remote_ui.hpp` / `core/transfer.cpp`.

The status value read, RX writes, and status notification subscription require
encrypted, authenticated BLE security. Secure Connections/passkey pairing is
mandatory, with a fresh passkey shown on-screen and entered using the central's
platform pairing UI. Unsupported pairing fails closed, never downgrades.
Only one connection and one persisted owner bond are allowed. Identity/IRK
exchange supports bonded private-address reconnects. A replacement owner or
repeat pairing is refused; store overflow never evicts an owner.

To reset ownership, hold the right-hand **KEY** button (active-low GPIO10)
for **3 seconds** while the board is running. A key held at boot is ignored
until released. The middle PWR button remains reserved for power control.
Anyone with physical access can reset
ownership. Forget the old pairing on the laptop before pairing it again.
Alternatively send this maintenance line on the USB Serial/JTAG console:

```text
clear-bonds
```

This disconnects the central, removes bonds through NimBLE's store API and
clears the owner marker, then permits first-owner pairing again. Physical USB
access therefore permits replacing the owner. NVS corruption/init failure does
**not** automatically erase anything or enable insecure pairing.

## USB rendered-screen capture

Disconnect Bluetooth before issuing `capture` or `motion-probe`. Both commands
are refused while connected, and the device rejects incoming connections while
the diagnostic runs, even if still visible to scanners. Wait for the end record
before reconnecting. A refused command logs a warning rather than a capture
record, so the capture helper may time out.

The exact additional serial command `capture` requests one capture through the
existing console reader and UI worker. It refuses to capture a visible pairing
code, pauses motion, locks rendering, and streams native **preadapter
RGB565 little-endian** pixels from `LV_EVENT_FLUSH_START`, before each existing
partial buffer is reused. It does not allocate a device-sized framebuffer,
replace the panel flush callback, or change the bond store.
After capture it resumes the same timer, excluding capture time from its phase;
capture does not cancel an attention pulse.

From the repository root, with the serial port otherwise unused:

```sh
firmware/.tools/idf-tools/python_env/idf6.1_py3.14_env/bin/python \
  firmware/tools/capture.py --output firmware/build/attention-capture.png
```

The host helper uses installed pyserial and Python's standard-library PNG/zlib
support. It validates one capture ID, strict sequence/coordinates, 480 distinct
960-byte rows, and the final success marker before saving PNG and `.rgb565`.
Interleaved ordinary logs are ignored; truncated, duplicate, missing, reordered,
malformed or failed records reject the capture, never produce a partial PNG.
Capture is bounded to 15 seconds on-device and 25 seconds on-host; existing
USB VFS output has bounded FIFO waits and may drop data when unread, which the
host coverage/format checks detect. Keep the port reader running throughout.

ASCII framing (hex payload, one record per line):

```text
C6CAP BEGIN <id> 480 480 RGB565_LE
C6CAP ROW <id> <sequence=0..479> 0 <y=sequence> 480 <1920 hex characters>
C6CAP END <id> 480 OK
```

This captures the MCU-rendered pixels being submitted toward the panel,
**not a photograph or physical panel readback**. User confirmation is still
required for physical legibility.

## Rendering and limits

480×480, 24 ordered widgets, 8192-byte JSON maximum, nesting ≤8. Text uses
prebuilt Montserrat fonts; text is single-line printable ASCII, at most 128 bytes,
clipped to its box. Unknown/duplicate keys, trailing data, invalid geometry,
fraction/exponent numeric representations and invalid colors are rejected.
Rectangles are filled; progress is a flat filled track plus the indicated
percentage. Local swipes switch apps; no touch data is exported over BLE.

Optional **v1 extensions**, validated identically by firmware and sender:

| Widget | Optional fields | Default / bounds |
| --- | --- | --- |
| screen | `background_end` | `#RRGGBB` at the bottom; absent means solid `background` |
| `text` | `font_size` | 16; only 12, 16, 20, 24, 32, 40, 48; actual line heights 15, 18, 22, 27, 35, 44, 52 |
| `text` | `align` | `"left"`; `"left"`, `"center"`, `"right"` |
| `rect` | `radius` | 0; integer 0..32 (LVGL clamps to the rectangle's geometry) |
| `rect` | `motion` | absent; `{"preset":"pulse","duration_ms":1400,"repeat":3}` |
| `rect.motion` | `color_end` | `#RRGGBB`; interpolate RGB instead of changing opacity |

Both new colors reject null, duplicates and malformed values. LVGL 9.6.1's
`lv_grad_init_stops` and `lv_grad_vertical_init` anchor two opaque stops to the
full 480-row fill, even when only the icon is invalidated. LVGL uses a temporary
480-entry color/opacity table, not a framebuffer. RGB565 quantization can
produce visible bands. Headless tests compare partial and full redraws byte for byte.

Finite pulse permits only rectangles with both sides ≤128 pixels, duration
1000..2000 milliseconds, repeat 1..3, and at most two animated rectangles per
screen. Explicit `repeat:"until_replaced"` opts into a continuous gentle pulse;
both sides must then be ≤64 pixels. Other strings and integer zero are rejected.
By default it varies fill opacity from 100% to 70% and back over each cycle.
With `color_end`, the same triangular phase drives `lv_color_mix` from `color`
to `color_end` and back at full opacity. A single 50-ms timer
invalidates only the animated regions; no animation layers/framebuffers are
allocated. Completion leaves the original solid fill visible and deletes the
timer. Screen replacement deletes the old timer; the static security passkey
screen pauses it until dismissal. Disconnect retains the current screen
and its motion: finite pulses finish; explicitly continuous pulses continue.
There is no full-screen flashing, blinking, text motion, per-cycle allocation
or growing animation state. The same one timer is reused for every cycle.

Existing documents retain 16px left-aligned text and square rectangles.
New font sizes require a box at least as tall as the actual line height, not
the font's name. Legacy 16px boxes of height 16 remain accepted and safely
clipped for compatibility; use height ≥18 for new 16px text.
The renderer checks the pinned fonts against this metric table and measures
labels with `lv_text_get_size`; it retains single-line expansion and the
per-task clip intersection. `LV_TEXT_FLAG_EXPAND` does not permit ink to escape
that clip.
Older firmware/senders reject these new fields; upgrade both sides.
These are flat v1 widgets, **not** the proposed v2 layout/motion engine.
The finite v1 128px pulse bound is distinct from the proposed v2 policy;
continuous v1 pulses use the narrower 64px bound and support rectangles only.
`sdkconfig.defaults` enables all seven real fonts; for an existing `sdkconfig`,
enable the matching `CONFIG_LV_FONT_MONTSERRAT_*` options there too, then run
`idf.py reconfigure`/`idf.py build`. Added defaults alone do not override existing
disabled font options.

The attention example uses solid coral `#F19689` and static
48px `AGENT` / `NEEDS YOU` text at y=220/318. Only the 64×64 rounded
backplate at (208,119) pulses from `#321B20` to `#2349C4` and back in
1800 ms with `repeat:"until_replaced"`. The `#FFF5DC` stem and dot stay fixed.
Boot and `examples/waiting.json` pulse the middle bar of a three-bar green
indicator every 2000 ms. The startup screen prompts users to open C6 Studio
and scan for displays. Only an active first pairing shows a six-digit code.
Swipe left to cycle Ready → Clock → legacy remote → named apps in slot order,
or right to reverse. Vacancies are skipped. Ready is onboarding only: the
first successful authenticated clock sync removes it and shows Clock if Ready
was visible. Ordinary BLE link closure leaves the current screen alone.
Studio's explicit Disconnect sends authenticated opcode 7 (zero argument, no
payload) to restore Ready until the next sync. Apps and pairing are retained.
Pairing disables navigation and always stays above the app. An upload without
`app` still replaces only the single volatile legacy screen.
The Clock shows `--:--` before sync. Each authenticated sender syncs local
hours and minutes plus seconds before BEGIN, then the board advances time
using its monotonic timer. No RTC or Wi-Fi is required. Resend after reboot,
travel or daylight-saving changes. The time is not persisted.

### Named apps

Add one top-level `app` object to a v1 screen, using the same BEGIN/DATA/COMMIT
transfer, widget limits and 8192-byte total document limit. For example:

```json
{"version":1,"app":{"id":"agent","lifetime":"timed","seconds":300},"background":"#123456","widgets":[]}
```

IDs match ASCII `[a-z][a-z0-9_-]{0,11}`. Sending an existing ID replaces that
slot (including its lifetime) and brings it forward; a new ID uses the first
vacancy. Four named apps fit; a fifth is rejected with `limit`, never evicted.

* `persistent`: restored in its slot on reboot, behind onboarding.
* `activity`: survives disconnect, not reboot. Send removal when the activity ends.
* `timed`: requires integer `seconds` from 1 through 86400; the other lifetimes
  forbid `seconds`. A monotonic deadline runs offline, independently of clock
  sync and paused motion, checked every 100 ms while LVGL is running. A new
  upload resets the deadline. Timed apps do not survive reboot.

Send `{"version":1,"remove":"agent"}` as a standalone transfer to end any
lifetime immediately. Already absent is success. Removal or expiry of the
visible app returns to the most recently visited surviving app, otherwise
home. Pairing stays visible if the underlying app expires.

Persistent JSON uses four bounded blob keys in NVS namespace `ui-apps`, separate
from the owner and NimBLE namespaces. The unchanged `0x6000` (24 KiB) NVS
partition is physically shared. Before writing a replacement, firmware checks
`available_entries` (already excluding the GC page), leaving 126 entries for
system/bond writes plus a blob overhead allowance. Four maximum-size documents
cannot all persist. Capacity or fragmentation may reject a save even on
replacement; reduce the document or remove another app. A failed save rolls
back the display. Startup revalidates stored documents. If the app store cannot
open or any slot fails to restore, all named uploads and removals return `render`
until a successful restart. This avoids shadowing unreadable IDs or reporting
them removed. Legacy uploads and navigation remain available. `clear-bonds` does
not erase apps; remove private apps before transferring ownership.

To read slots, send an authenticated eight-byte RX frame with version 1,
opcode 6, nonzero little-endian uint32 request ID and little-endian uint16
slot index 0..3. No payload. Poll protected status for the matching 20-byte
reply (no notification). Bytes 0..6 are version 1, opcode 6, request ID and
one-byte index. Byte 7: bits 0..1 vacant/persistent/timed/activity (0..3),
bit 2 legacy present, bits 3..5 current app (0 Ready, 1 Clock, 2 legacy,
3..6 named). Bytes 8..19 are the zero-padded ASCII ID, all zero if vacant.
The next command replaces the reply; a new connection starts with normal
12-byte status. Invalid or busy requests use normal rejection status.

### Clock and motion

The digital face uses rounded segments drawn locally; only the colon and
five-second markers need refreshing between minute changes. To regenerate
the desktop example after building the native display tests, from project root:

```sh
firmware/build-native/remote_ui_display_tests --clock firmware/build/clock.rgb565
python3 firmware/tools/capture.py --from-rgb565 firmware/build/clock.rgb565 --output design/screens/clock.png
```

Send the example using the existing bonded-device command:

```sh
cargo run --locked --manifest-path sender/Cargo.toml -- send \
  examples/attention.json --device YOUR_DEVICE_ID
```

Sending another JSON screen cancels/releases the old timer. A finite integer
repeat remains supported unchanged. Native actual-render tests verify pixel
changes at pulse peaks, survival after 100 cycles, capture pause/resume, and
timer deletion on replacement. Physical visibility still requires the user.

BLE callbacks enqueue eight bounded 20-byte frames. A worker handles parsing,
10-second inactivity expiry, disconnect cleanup, epoch isolation and rendering;
the independent console task cannot block it. Status is retained for read
fallback; notification failures are logged and nonfatal. Disconnect retains the
last screen; reboot shows onboarding with only persistent named apps restored.

No PSRAM/full framebuffer is used: a single 20-line RGB565 partial buffer is
19,200 bytes. LVGL has a 128-KiB arena. Screen models have fixed-size storage.
Each named slot adds one fixed screen model (≤4608 bytes) and at most one
paused motion timer when hidden. A shared extra screen stages replacements.
Detectable allocation/draw-task failures roll back and return render error,
not applied. Low-heap candidates are refused with 32-KiB LVGL headroom required.
Panel/DMA failures after submission cannot be certified by application status.

## Validation boundary

Earlier gradient build verified locally with ESP-IDF 6.1.1: board generation, `idf.py build`, and
`idf.py size` succeed. The gradient image is 1,763,312 bytes (`0x1ae7f0`),
with 58% of the 4-MiB application partition free. Static DIRAM use is 266,449
bytes, leaving 185,663 bytes before runtime allocations. Native CTest passes
5/5 with the optional native display checks; parser/transfer tests use
ASan/UBSan. Sender tests pass 6/6, `cargo fmt` and
`cargo clippy --all-targets -- -D warnings` pass. The sender CLI validates all
three examples, including the unchanged 716-byte dashboard.

On 2026-12-29, after verifying the original flash backup's SHA256 manifest
without changing it, the tested image was flashed to the authorized Waveshare
ESP32-C6-Touch-AMOLED-2.16 on `/dev/cu.usbmodem1101`; flash writes were verified.
The existing Mac owner bond reconnected without new pairing intervention and
the application acknowledged the attention example.
The gradient example was acknowledged as `Screen applied (710 bytes).`
Only the application at `0x10000` was written. USB captures in `firmware/build/`
include `waiting-boot.png`, `attention-tight.png`, `attention-ink.png` and
`attention-cobalt.png`. The last two differ at 3,664 pixels, all inside the
backplate. The `motion-probe` serial command observed 23 distinct RGB565 values
at (232,125) in 120 normal refreshes over six seconds.
The first 793-byte design was **not a physical pass**: the user reported
overlapping text and a cut-off `g`. Native actual-font rendering reproduced
descender clipping caused by using 40/48px font names as 40/48px line-box
heights instead of 44/52px. The revised example uses properly spaced
boxes; a full 480-row USB capture is validated separately from a user inspection.
The selected USB capture shows ink at y=119–182, 229–262 and 327–360,
leaving 119 rows above and below versus 123/131 for the tighter variant.
This is not a physical-glass pass; the user must confirm the new display.

An application acknowledgment does not certify the physical pixels or their
legibility, animation frame rate, peak RAM, maximum-size repeated-update
stability, or all recovery behavior. Those remain hardware/user checks;
this is not full hardware qualification.
