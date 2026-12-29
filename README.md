# C6 Remote UI over BLE

Send a JSON-defined screen from a Rust laptop application to the
[Waveshare ESP32-C6-Touch-AMOLED-2.16](https://github.com/waveshareteam/ESP32-C6-Touch-AMOLED-2.16).
The ESP32 renders widgets locally on its 480 x 480 AMOLED using LVGL.
This is **not screen mirroring** and does not execute HTML or downloaded code.

```text
Laptop: JSON file -> Rust CLI -> Bluetooth LE -> ESP32: validate -> LVGL screen
```

The desktop app and command-line bridge share one Rust validator and BLE
transport. Firmware uses ESP-IDF/C++ and the vendor's board/display integration.

## C6 Studio desktop app

Download the ZIP for **macOS (Apple silicon)** or **Windows (x64)** from
[GitHub Releases](https://github.com/ameydeshpande30/ESP32-C6-Touch-AMOLED-2.16-UI-Remote/releases).
Compare its SHA-256 digest with `SHA256SUMS`, then extract the archive.
Move **C6 Studio.app** to Applications or **C6 Studio.exe** to a permanent
folder. For automatic startup, follow step 4 for your OS below. The macOS app
is ad-hoc signed, not notarized; the Windows executable is unsigned. Your OS
may block downloaded builds. You can build locally instead.

The same Rust UI targets macOS, Windows and Linux. Only macOS has been tested
with this board. Install Rust 1.88+ and the native build tools for your OS:
Xcode Command Line Tools on macOS, Visual Studio C++ Build Tools on Windows,
or `build-essential pkg-config libdbus-1-dev` on Debian/Ubuntu with BlueZ
and a graphical desktop.

To try Studio without installing it, run this from the project root:

```sh
cargo run --locked --release --manifest-path sender/Cargo.toml --features desktop -- studio
```

### Install on macOS and open at login

1. Install [Rust](https://rustup.rs/) and run `xcode-select --install` if
   Xcode Command Line Tools are not already installed.
2. From the project root in Terminal, run `sh macos/build.sh`. This builds,
   locally signs and opens the app. Quit that copy with **Command-Q**.
3. Run `open macos/.build` and drag **C6 Studio.app** into **Applications**.
   Open the installed copy and allow Bluetooth access when prompted. You can
   review access in **System Settings → Privacy & Security → Bluetooth**.
4. To launch automatically, open **System Settings → General → Login Items
   & Extensions** (called **Login Items** on some versions). Under **Open at
   Login**, click **+**, select **C6 Studio** in Applications and click **Open**.
   To disable it, select the entry and click **−**.

### Install on Windows and open at sign-in

1. Install [Rust](https://rustup.rs/) with the MSVC toolchain and
   [Visual Studio Build Tools](https://visualstudio.microsoft.com/downloads/)
   with **Desktop development with C++** and a Windows SDK. Reopen PowerShell.
2. From the project root, build the desktop executable and copy it to a
   per-user installation folder:

   ```powershell
   cargo build --locked --release --manifest-path sender/Cargo.toml --features desktop
   if ($LASTEXITCODE -ne 0) { throw "C6 Studio build failed" }
   $install = Join-Path $env:LOCALAPPDATA "Programs\C6 Studio"
   New-Item -ItemType Directory -Force -Path $install | Out-Null
   Copy-Item .\sender\target\release\c6-ui.exe "$install\C6 Studio.exe" -Force
   explorer.exe $install
   ```

3. Double-click **C6 Studio.exe** to verify it opens. No arguments are needed.
4. To launch automatically, press **Win+R**, enter `shell:startup` and press
   **Enter**. Right-drag the installed **C6 Studio.exe** into that folder and
   choose **Create shortcuts here**. To disable startup, delete only the shortcut.

On either platform, sign out and back in to verify Studio opens once. To update,
quit Studio and replace the installed copy at the same path. Startup opens
Studio and its loopback API, but does not select a display or send a screen.

### Using Studio

**Agent needs you** is an editable timed example, not a built-in integration.
Browse the carousel, then choose **+ New app** to customize Agent,
Ready, Dashboard or Complete using text, color and motion controls. You can
also drop a v1 JSON file onto the window. You can edit offline; opening an
example never sends it.

Click **Scan for displays**. Studio selects a single result automatically.
If several displays appear, choose yours by ID. Click **Verify display**.
After unpairing, scan again because the Bluetooth ID can change.
On first use enter the six-digit code shown on the display in the system
Bluetooth prompt, not Studio. Already paired displays normally skip the prompt.
Verification syncs the clock and reads active apps without uploading a screen.
**Verified** means you can send apps this session, not that Bluetooth stays
connected. Use **Refresh** beside the display picker after swiping, external
updates or expiry. Active Apps shows a snapshot, not a live subscription.

**Disconnect** asks the selected display to return to the setup screen and
clears selection and verification for all displays in this Studio session.
If the board is unreachable or running older firmware, Studio disconnects
locally and reports the missing confirmation. It keeps drafts, apps and pairing. Studio and
the local API cannot send again until you select and verify a display.
The button is disabled while a Bluetooth operation is in progress.

**Buttons** (screen facing you, buttons along the top): left **BOOT**, middle
**PWR**, right **KEY**. On battery, short-press PWR to turn on and long-press
PWR to turn off.

**Pair a different laptop:** With the display powered on, hold **KEY** for
**3 seconds**. This disconnects the current laptop, removes the board's
owner bond and returns to setup. It does not delete saved apps.
Forget `C6-Remote-UI` in the old laptop's Bluetooth settings before using
that laptop again. Scan and verify on the new laptop to see the passkey.

### Active apps and agent hooks

Studio starts its API on `127.0.0.1:47832` automatically. **Any local process,
including other users' programs, can send or remove apps without a token.**
Browser-origin requests are rejected. The API targets the selected display
after successful verification in this session.
Until then it returns HTTP 503. Bluetooth pairing is still required.
**Stop local API** in the footer stops new requests until restarted or Studio reopens;
an in-progress send may finish.

The [c6-display skill](.github/skills/c6-display/SKILL.md) explains the themes
and templates. Its [Node helper](.github/skills/c6-display/hook.mjs) runs from
the project root with Node.js 18+. Attach each command to the corresponding
event in your agent, not all at once:

```sh
node .github/skills/c6-display/hook.mjs build build-1       # started, progress unknown
node .github/skills/c6-display/hook.mjs build build-1 45    # measured progress
node .github/skills/c6-display/hook.mjs attention ask-1     # approval needed
node .github/skills/c6-display/hook.mjs done ask-1          # approval resolved
node .github/skills/c6-display/hook.mjs done build-1        # finished or cancelled
node .github/skills/c6-display/hook.mjs complete result-1   # optional, success only
```

Append `--print` to inspect JSON offline. Other applications
can POST the same v1 JSON to `http://127.0.0.1:47832/v1/screen` with
`Content-Type: application/json`. Wait for
HTTP 200 and `{"applied":true}` before submitting another update. HTTP 409
means busy; if a request times out, refresh Active Apps before retrying.
Use a separate ID for an alert so dismissing it does not delete the build.

The ESP32 runs the screens, so swiping and expiry work even with Studio closed.
Each integration owns a short ID (`[a-z][a-z0-9_-]{0,11}`). Reuse that ID to
replace its screen, or use separate IDs for concurrent jobs. The ID identifies
an app, not an access-control boundary: the bonded laptop manages all apps.

| Lifetime | Use it for | When it disappears |
| --- | --- | --- |
| `timed` | Agent needs attention | `done`, timeout (default 300 seconds), or reboot |
| `activity` | Build progress | `done` or reboot, not BLE disconnect |
| `persistent` | A pinned screen | Explicit removal |

There are four named slots. Persistent documents share the board's 24 KiB
NVS partition with Bluetooth settings. Storage checks reserve space for bonds;
four maximum-size documents will not fit. Use small pinned screens and prefer
activity or timed updates for frequent changes to avoid flash wear.

With the release binary on `PATH`, substitute the ID from `c6-ui list`.
Connect your agent's **attention requested** hook to `show` and its **resolved,
completed, failed and cancelled** hooks to `done`:

```sh
c6-ui show agent examples/attention.json --device DEVICE_ID --seconds 300
c6-ui done agent --device DEVICE_ID
```

`done` removes the app as soon as the command reaches the display, even if the
timer has not finished. If the agent crashes or the laptop is out of range,
the device expires the alert itself. A second `show` restarts its timeout.
The CLI does not install hooks or monitor your agent automatically. Configure
absolute paths in hook runners, wait for each command to finish, and log failures.
Use one ID per session if an older completion could dismiss a newer request.

```sh
c6-ui show build examples/dashboard.json --lifetime activity --device DEVICE_ID
c6-ui apps --device DEVICE_ID
c6-ui done build --device DEVICE_ID
```

Use `-` instead of a filename for generated JSON. `show` adds a top-level
`"app":{"id":"agent","lifetime":"timed","seconds":300}` to a v1 screen.
Only timed apps accept `seconds` (1–86400). `done` sends the separate command
`{"version":1,"remove":"agent"}`. Plain `send` without `app` still uses the
single legacy slot; it does not create a timed alert.

### Send updates from another app

Use `c6-ui` (`c6-ui.exe` on Windows) as a one-shot bridge. Start it with
`send - --device DEVICE_ID`, write one complete UTF-8 v1 document to stdin,
then close stdin. No GUI, agent plugin or network listener is required.
Wait for exit status zero before submitting the next update. Report stderr on
failure; do not automatically replay an ambiguous transfer.

For example, from the project root after the release build, this Node.js
snippet validates a generated update without touching Bluetooth:

```js
const { spawnSync } = require("node:child_process");
const binary = "./sender/target/release/c6-ui" + (process.platform === "win32" ? ".exe" : "");
const screen = require("./examples/dashboard.json");
const progress = 85;
screen.widgets.find(w => w.type === "progress").value = progress;
screen.widgets.find(w => w.text?.endsWith("%")).text = `${progress}%`;
const result = spawnSync(binary, ["check", "-"], {
  input: JSON.stringify(screen), encoding: "utf8"
});
if (result.error) throw result.error;
if (result.status !== 0) throw new Error(result.stderr);
console.log(result.stdout);
```

To send, replace `["check", "-"]` with `["send", "-", "--device", deviceId]`
using the ID from `c6-ui list`. The bridge accepts files too; see below.

## UI design studio

Open [preview/index.html](preview/index.html) directly in a browser. It is
self-contained: no server, packages, account or network connection is required.
Swipe or drag horizontally across the preview to cycle through the four examples,
or use their buttons. Applied edits stay with each example until reset or reload.
This navigation is local to the browser and sends no BLE commands.

The HTML concept demonstrates a tiny attention display, not a miniature
dashboard: muted coral for attention, green for completion, adjustable text,
small-icon motion and a calm waiting/clock preview. The attention example keeps
only an exclamation icon and "AGENT NEEDS YOU"; detailed review information stays
on the laptop. The approximate desk-size mode
uses the display's derived 38.8-mm width; browser millimeters are not calibrated.

**This is not a BLE-connected editor.** Its exported documents illustrate the
proposed [v2 JSON contract](design/ui-protocol-v2.md) and
[JSON Schema](design/ui-v2.schema.json), not the current v1 wire document.
Do not send those exports to v1 firmware. The browser clock uses laptop time;
exporting it produces a static text snapshot.

### Clock and swipe navigation

At startup the display prompts you to open C6 Studio and scan for displays.
Only first-time pairing shows a code. After the first clock sync, swipe left to cycle
**Clock → legacy screen (if present) → active named apps → Clock**.
Swipe right to reverse. Empty slots are skipped. Pairing blocks navigation.
The Rust sender synchronizes the laptop's local time before each screen transfer.
The clock runs offline in 24-hour format. It shows `--:--` until synced after
boot; resend after a timezone or daylight-saving change. No Wi-Fi or RTC setup.

The clock uses ivory hours and lime minutes. The colon pulses each second;
each segment below the time marks five seconds. The desktop thumbnail is an
[example rendered by the firmware's LVGL draw code](design/screens/clock.png).

## Status and safety

This is an initial implementation, not hardware-certified firmware. Physical
pairing, screen delivery, timed expiry, dismissal and persistence across reboot
have been exercised on the board. Maximum-complexity
RAM headroom and sustained-update stability are not established. Software tests
alone do not establish those properties. Flashing is never automatic.

Save any existing device settings you need and obtain the vendor's
[factory recovery image](https://github.com/waveshareteam/ESP32-C6-Touch-AMOLED-2.16/tree/main/firmware)
before flashing. Installing application firmware can replace the existing
demo and its storage layout. Build and flashing instructions are in
[firmware/README.md](firmware/README.md).

## Build and debug the display

Start in the project root. For a first build, follow the
[board setup](firmware/README.md#build-no-hardware-needed) to select the ESP32-C6
and generate the Waveshare configuration. For subsequent builds with the local
ESP-IDF installation, run these commands in the same terminal:

```sh
cd firmware
export IDF_TOOLS_PATH="$PWD/.tools/idf-tools"
. .tools/esp-idf/export.sh
export IDF_EXTRA_ACTIONS_PATH="$PWD/managed_components/espressif__esp_board_manager"
idf.py build
idf.py size
```

To debug without hardware, run the [native tests](firmware/README.md#native-checks)
with `REMOTE_UI_DISPLAY_TESTS=ON` after fetching the managed dependencies. These
exercise the LVGL draw callback and actual font metrics, not the BLE radio.

On macOS, identify the board with `ls /dev/cu.usbmodem*`. **Only after verifying
the port and backing up the original flash**, substitute your port below:

```sh
PORT=/dev/cu.usbmodem1101
idf.py -p "$PORT" flash monitor
```

Check startup logs for display initialization, BLE advertising and resets.
Exit the monitor with `Ctrl+]` before capturing. For later log-only sessions use
`idf.py -p "$PORT" monitor` (opening the monitor may reset the board). No flash
is needed to change just the JSON.

From the same terminal, return to the project root. Use the ID reported by
`list` below and complete pairing in the OS prompt before capturing:

```sh
cd ..
cargo run --locked --manifest-path sender/Cargo.toml -- list
cargo run --locked --manifest-path sender/Cargo.toml -- check examples/attention.json
cargo run --locked --manifest-path sender/Cargo.toml -- \
  send examples/attention.json --device 'DEVICE_ID'
python firmware/tools/capture.py --self-test
python firmware/tools/capture.py --port "$PORT" --output firmware/build/attention.png
open firmware/build/attention.png
```

If the sender rejects a new field, rebuild both sides. If USB capture times
out, close other serial readers and confirm the board runs capture-enabled
firmware. The [480 x 480 capture](firmware/README.md#usb-rendered-screen-capture)
shows the pixels LVGL sent to the panel, not the glass. Check margins and
descenders here; for motion, compare captures taken at different phases with
different output filenames. Capture briefly pauses the pulse.

## Laptop setup

Install Rust 1.88 or newer with Cargo, then:

```sh
cargo build --locked --manifest-path sender/Cargo.toml
cargo run --locked --manifest-path sender/Cargo.toml -- check examples/dashboard.json
```

`check` validates a file without initializing Bluetooth or connecting to a board.

After building and flashing the device firmware:

```sh
# Power the board, enable Bluetooth, and allow your terminal Bluetooth access.
cargo run --locked --manifest-path sender/Cargo.toml -- list

# Copy the exact device ID printed above. Keep the quotes.
cargo run --locked --manifest-path sender/Cargo.toml -- \
  send examples/dashboard.json --device 'DEVICE_ID'
```

On macOS, check **System Settings > Privacy & Security > Bluetooth** if scanning
is denied. Keep the board visible during first use: enter its displayed passkey
in the OS pairing prompt. The sender does not collect passkeys or implement its
own cryptography. Protected GATT access requests authenticated BLE pairing.
An unsupported pairing flow is an error, not a reason to enable open writes.

One bonded laptop controls the display. See the firmware instructions for
deliberate bond reset before switching laptops. Other applications holding a
connection may prevent the device from advertising.

The CLI reports `Screen applied` only after a matching device application
acknowledgement, not merely after Bluetooth accepts the bytes. A timeout after
commit means the outcome may be unknown: look at the screen before resending.
There is no automatic replay. Ctrl-C during transfer disconnects; an incomplete
screen must not replace the previous valid one.

## Designing a screen: Smallform

**One screen, one message.** On this roughly 39 mm square display, the icon
should tell you whether to look up, and the headline should tell you why.
Keep details on the laptop. The first two images are USB captures of the same
screen at different phases. The third uses the native LVGL renderer.

| Attention: ink | Attention: cobalt | Waiting |
| :---: | :---: | :---: |
| ![Dark alert icon over AGENT NEEDS YOU](design/screens/attention-ink.png) | ![Cobalt alert icon with the same stationary text](design/screens/attention-cobalt.png) | ![Open C6 Studio and scan for displays](design/screens/waiting-boot.png) |

### Pick colors by meaning

These are design recipes, **not** a `theme` field in v1. Copy the hex values
into the screen and widgets. Use solid fills to avoid banding on the RGB565 panel.

| State | Palette | `background` | `background_end` | Text `color` | Visual cue |
| --- | --- | --- | --- | --- | --- |
| Needs attention | Coral | `#F19689` | omit | `#321B20` | Cream `#FFF5DC` exclamation on ink cycling to cobalt `#2349C4` |
| Working | Glacier | `#B0D7E4` | omit | `#173340` | Progress fill `#1D485D` on track `#9CC6D5` |
| Complete | Moss | `#D6ED87` | omit | `#1E301B` | Dark green `#26421F` indicator, then still |
| Waiting | Night | `#151A17` | omit | `#F2F5ED` | Soft green `#D6ED87` ready light |

Use a label or symbol as well as color. Check contrast at both ends of a
gradient and both phases of a pulse. Aim for at least 4.5:1 for text.
Subtle gradients may show bands on the RGB565 display; omit `background_end`
if an even fill looks better.

### Tune these JSON parameters first

1. **Position and balance.** Start with [attention.json](examples/attention.json)
   or [waiting.json](examples/waiting.json). The canvas center is `(240, 240)`.
   For a 64 px icon, use `x: 208` (`(480 - 64) / 2`) and `radius: 16`.
   The attention example has 119 px of visible space above and below the
   composition. Balance visible pixels, not just widget boxes.
2. **Typography.** For a centered headline, use `x: 24`, `width: 432`,
   `align: "center"` and `font_size: 40` or `48`. Use one widget per line.
   Keep labels short; a valid box can still clip a long string. Size `height`
   for the actual Montserrat line, including descenders such as `g` and `y`:

   | `font_size` | 12 | 16 | 20 | 24 | 32 | 40 | 48 |
   | --- | --- | --- | --- | --- | --- | --- | --- |
   | Recommended minimum `height` (px) | 15 | 18 | 22 | 27 | 35 | 44 | 52 |

3. **Layers and motion.** Draw the icon background first, then its details.
   Animate only the background rectangle. Use `duration_ms: 1800` and
   `repeat: "until_replaced"` for attention, or `repeat: 1` for completion.
   See [animation in JSON](#animation-in-json-v1) for limits.
4. **Verify.** Run `cargo run --locked --manifest-path sender/Cargo.toml -- check examples/attention.json`
   with your file path. This checks the document, not visual fit. Send it and
   [capture the screen](#build-and-debug-the-display) to inspect spacing,
   clipping and contrast at desk size.

## Screen format

See [examples/dashboard.json](examples/dashboard.json) for a complete example.
Each file replaces the whole screen:

```json
{
  "version": 1,
  "background": "#101820",
  "widgets": [
    {
      "type": "text",
      "x": 40,
      "y": 120,
      "width": 400,
      "height": 32,
      "text": "Hello from Rust",
      "color": "#FFFFFF"
    }
  ]
}
```

| Widget `type` | Additional required fields |
| --- | --- |
| `text` | `text`, `color` |
| `rect` | `color` |
| `progress` | `value` (0..100), `color`, `track` |

All widgets require integer `x`, `y`, `width`, `height`. Coordinates start at
the top-left of the logical display; dimensions must be positive, and the box
must fit within 480 x 480 pixels. On a physically rounded display, keep important
content away from the corners. Array order determines drawing order.

- Colors are exactly `#RRGGBB`, case-insensitive. Add a top-level
  `"background_end": "#F47779"` for a vertical gradient from `background`
  at the top to `background_end` at the bottom. Omit it for a solid fill.
- Text is single-line printable ASCII, with at most 128 bytes per widget.
  Optional `font_size` selects an embedded size: 12, 16 (default), 20, 24, 32, 40
  or 48. Optional `align` is `left` (default), `center` or `right`.
  Allow room for the actual font line height, not just its nominal size:
  the 16-pixel font has an 18-pixel line height, and the 48-pixel font needs 52.
  Non-ASCII text and control characters are rejected. See
  [firmware/README.md](firmware/README.md) for renderer geometry requirements.
- Rectangles support rounded corners and resource-limited pulse animation;
  see [firmware/README.md](firmware/README.md) for the supported style fields.
- At most 24 widgets, 8192 UTF-8 bytes per document, and 8 levels of JSON nesting.
  An empty widget array clears the screen to the background color.
- Unknown fields/types, duplicate keys, trailing non-whitespace content, invalid
  numeric values and unsupported versions are rejected.
- Limits are implementation bounds, **not measured hardware capacity**.
  Invalid/incomplete transfers retain the last valid screen.
- Disconnecting does not clear screens or stop timers. Only explicitly
  persistent named apps are intended to survive reboot.

There are no application touch events, images, on-device UI editor, Wi-Fi or OTA
features. BLE is suitable for occasional status screens, not video or
high-frame-rate updates.

### Animation in JSON (v1)

Add `motion` to a rectangle to animate it locally. For example, this complete
screen shows a breathing ready light above a stationary label:

```json
{
  "version": 1,
  "background": "#151A17",
  "widgets": [
    {
      "type": "rect", "x": 224, "y": 174, "width": 32, "height": 32,
      "radius": 16, "color": "#D6ED87",
      "motion": {"preset": "pulse", "duration_ms": 2000, "repeat": "until_replaced"}
    },
    {
      "type": "text", "x": 24, "y": 248, "width": 432, "height": 44,
      "font_size": 32, "align": "center", "text": "Ready when you are.", "color": "#F2F5ED"
    }
  ]
}
```

`duration_ms` is one full fade out and back (1000–2000 ms). Use `repeat: 1`,
`2` or `3` for a finite pulse, or `"until_replaced"` to continue even after BLE
disconnects. Send a new screen without `motion` to stop it. No per-frame BLE
writes are needed. Up to two rectangles can pulse; each side is limited to 64 px
for continuous motion or 128 px for finite motion. Text and progress widgets
do not animate in v1. See [attention.json](examples/attention.json) for an icon
with a pulsing background and stationary foreground. Add `"color_end": "#2349C4"`
inside `motion` to cycle from the rectangle's `color` to cobalt and back instead
of varying opacity. Both gradient and color pulse require updated v1 firmware
and sender.

## BLE protocol v1

The advertised name is `C6-Remote-UI`. Select by discovered device ID, not name
alone. The service uses familiar Nordic-UART UUIDs but a **custom binary
protocol**, not a generic UART text stream:

| Attribute | UUID | Operations |
| --- | --- | --- |
| Service | `6e400001-b5a3-f393-e0a9-e50e24dcca9e` | discovery |
| RX | `6e400002-b5a3-f393-e0a9-e50e24dcca9e` | authenticated write with response |
| Status | `6e400003-b5a3-f393-e0a9-e50e24dcca9e` | authenticated read / notify |

Integers are little-endian. Every frame is 8..20 bytes:

| Bytes | Meaning |
| --- | --- |
| 0 | protocol version, `1` |
| 1 | opcode |
| 2..5 | nonzero 32-bit transfer ID |
| 6..7 | 16-bit argument |
| 8..19 | optional payload, at most 12 bytes |

| Opcode | Argument | Payload |
| --- | --- | --- |
| `1` BEGIN | complete document length, 1..8192 | none |
| `2` DATA | exact byte offset | 1..12 document bytes |
| `3` COMMIT | zero | none |
| `4` ABORT | zero | none |
| `5` CLOCK | local minutes since midnight, 0..1439 | one byte: seconds, 0..59 |
| `6` LIST | slot index 0..3 | none |
| `7` END SESSION | zero | none |

END SESSION returns to setup without clearing apps or pairing. It acknowledges
`applied` with zero bytes received. Ordinary BLE link closure does not end a session.

LIST uses a protected status **read** instead of a transfer acknowledgement.
The 20-byte reply contains version 1, opcode 6, request ID (LE u32), slot
index, flags, then a 12-byte zero-padded app ID. Flags bits 0–1 encode empty,
persistent, timed or activity (0–3); bit 2 indicates a legacy screen. Bits
3–5 identify Ready (0), Clock (1), legacy (2), or a named slot (3–6).

CLOCK is a separate authenticated request before BEGIN with its own nonzero ID.
It returns `applied` with zero received bytes and does not replace a screen.
Use clock-enabled firmware with the current Rust sender. Older senders can still
upload screens but do not set the clock.

Only one transfer may be active. A DATA offset must equal bytes received;
duplicates, gaps and overflow are errors. COMMIT requires all bytes.
An inactive transfer expires after approximately 10 seconds; disconnect also
discards incomplete state. The sender authorizes access before BEGIN.

Except for the LIST reply above, status is exactly 12 bytes:

| Bytes | Meaning |
| --- | --- |
| 0 | protocol version, `1` |
| 1 | state: idle `0`, receiving `1`, applied `2`, rejected `3` |
| 2..5 | transfer ID |
| 6..7 | error code |
| 8..9 | document bytes received |
| 10..11 | reserved, zero |

Codes: `0` OK, `1` malformed, `2` busy, `3` order/incomplete, `4` limit,
`5` schema, `6` render/allocation, `7` timeout, `8` unauthorized, `9` cancelled.

Subscribe before transfer, and correlate every status by transfer ID and byte
count. The last status can also be read if a notification is lost. Wait for a
receiving acknowledgement after BEGIN and each DATA frame to apply backpressure;
wait for `applied` after COMMIT. Never treat a GATT write response as proof that
a screen was applied. Transfer IDs correlate messages; they are not credentials.

The sender deliberately uses 20-byte frames even if the negotiated MTU is larger.
This favors portability over throughput.

## Development checks

To publish a desktop release, push an annotated `vX.Y.Z` tag matching the
version in [Cargo.toml](sender/Cargo.toml) on the intended commit. GitHub
Actions publishes both ZIPs and checksums only after the matrix passes.
Branch pushes, pull requests and manual runs do not publish releases.

```sh
cargo fmt --manifest-path sender/Cargo.toml --check
cargo test --locked --manifest-path sender/Cargo.toml
cargo test --locked --manifest-path sender/Cargo.toml --features desktop
cargo clippy --locked --manifest-path sender/Cargo.toml --features desktop --all-targets -- -D warnings
```

Firmware native tests and ESP-IDF build commands are documented in
[firmware/README.md](firmware/README.md). Native tests cover protocol and schema
behavior, not board drivers or the BLE radio.

Verified locally: Rust tests, formatting, Clippy, sample validation, firmware
native tests with address/undefined-behavior sanitizers, and the ESP-IDF build
for ESP32-C6. Basic secure pairing and dashboard replacement were also exercised
on the physical board. Linker reports and short sample runs are **not** proof
that every allowed design fits or that sustained updates are stable.
