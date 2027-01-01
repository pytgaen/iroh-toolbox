# Desktop app (experimental)

!!! warning "Experimental — may be removed"
    `iroh-toolbox-gui` is **experimental**. Its interface, packaging and
    availability may change substantially, and the desktop app **may be removed
    in a future release**. The command-line tool (`iroh-toolbox`) remains the
    primary supported interface.

`iroh-toolbox-gui` is an experimental desktop window for pairing machines,
transferring and sharing files, holding private encrypted chats, and running
relay and peer diagnostics. It shares the same identity, peer book,
configuration and wire protocols as the command line, and interoperates with
`iroh-toolbox` in both directions.

The desktop crate lives in `gui/` with its own `Cargo.lock` so the command-line
build never depends on its UI toolkit.

## Download or build

### Prebuilt archives (experimental)

Tagged releases publish experimental `iroh-toolbox-gui` archives alongside the
command-line archives and the shared `iroh-toolbox-vX.Y.Z-sha256sums.txt`
manifest on [Releases](https://github.com/pytgaen/iroh-toolbox/releases):

| Platform | Experimental GUI archive |
| --- | --- |
| Linux x86_64 (glibc 2.28 or newer) | `iroh-toolbox-gui-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz` |
| macOS arm64 (Apple silicon, macOS 13+) | `iroh-toolbox-gui-vX.Y.Z-aarch64-apple-darwin.tar.gz` |
| Windows x86_64 | `iroh-toolbox-gui-vX.Y.Z-x86_64-pc-windows-msvc.zip` |

A desktop app archive that fails its checks is left out of the release, and the
release notes say so. Each archive includes `THIRD-PARTY.txt`, with the notices
and licenses of the Rune toolkit and the Inter fonts.

The `install.sh` and `install.ps1` scripts install only the command-line tool
(`iroh-toolbox`). To use the desktop app from a release archive, verify it
against `iroh-toolbox-vX.Y.Z-sha256sums.txt`, extract it, and run
`iroh-toolbox-gui` (or `iroh-toolbox-gui.exe` on Windows). On macOS, the
executable is not notarized: if macOS blocks a browser download, run
`xattr -d com.apple.quarantine ./iroh-toolbox-gui`.

### Build from source

Building the desktop app requires Rust 1.99 or later (the same minimum version
as the command line) and the repository's `mise` tasks or Cargo:

```sh
mise run gui:run
# Or directly:
cargo run --locked --manifest-path gui/Cargo.toml
```

Pass `--config FILE` when launching from a desktop shortcut that does not
inherit your shell environment:

```sh
iroh-toolbox-gui --config /path/to/toolbox.toml
```

The app also reads `IROH_TOOLBOX_CONFIG`, `IROH_TOOLBOX_RELAY`,
`IROH_TOOLBOX_TOKEN` and `IROH_TOOLBOX_TIMEOUT`, just like the command line.
Without custom configuration it uses iroh's public relays and displays the
active relay under **Machines**.

### System requirements and build size

- **Linux:** the prebuilt archive needs glibc 2.28 or newer (a static musl
  executable cannot open a window). At run time the app loads `libxkbcommon`,
  plus `libwayland-client` on Wayland, or `libxcb` and `libxkbcommon-x11` on
  X11. File and folder dialogs need an XDG desktop portal; without one the app
  says so, and you can still drop an item on the window.
- **Windows:** release builds (`--release`) compile with the Windows GUI
  subsystem (`windows_subsystem = "windows"`) and an embedded application icon,
  so launching `iroh-toolbox-gui.exe` does not open a background console window.
- **macOS:** prebuilt archives target Apple silicon (`aarch64-apple-darwin`,
  macOS 13+) and are not notarized by Apple. Intel Macs require a source build.
- **Disk space:** building `gui/` compiles the Rune UI toolkit and its
  rendering dependencies into `gui/target/`, which takes several gigabytes.
  Run `cargo clean --manifest-path gui/Cargo.toml` to reclaim build artifacts
  afterward.

## Everyday workflows

The app opens on **Chat**. The four tabs are **Chat**, **Files**, **Machines**
and **Diag**. Use **Transfers** at the bottom of any tab to check progress,
copy a code, stop a job or review a completed transfer. Click **Back** to
return to the previous tab.

### Chat and file offers

One person can join a chat at a time. Choose one of three actions on **Chat**.

- **Open for paired machines** lets a paired machine join without a code.
- **Create one-time code** invites a guest with six words. Both people must
  confirm a six-digit number. Paired machines can also join directly, even
  after the code expires.
- **Join existing chat** opens the connection screen. Choose a paired machine
  and click **Join**, or enter the host's six words and click **Join with code**.
  The host must open the chat first. Direct-only mode supports paired chat.

During a chat, you can check the connection and exchange files.

- The session header displays how the other participant was admitted
  (**Admitted by code** or **Paired machine: NAME**) and connection or
  reconnection status. Messages render as plain text only, stay in memory for
  the session and are never written to disk or diagnostic logs. The **Chat**
  tab counts what arrives while another tab is shown. A message can hold up to
  128 KiB. A longer one stays in the text field.
- Use **Attach file** or **Attach folder** to offer files inside the chat.
  Incoming offers show **Accept…** (opening a destination folder picker every
  time, with **Replace** confirmation when items already exist) and **Refuse**.
  Completed incoming offers provide **Show in folder**.
- Leaving a chat or closing the window sends a clean goodbye so the other side
  does not wait for reconnection.

### Pair two machines

Open **Machines → Pair a machine**. Choose **Create a code** on one machine
and **Type a code** on the other. You can also use the command line on
either side with `iroh-toolbox pair` or `iroh-toolbox pair code:`.

Both machines display a six-digit number. Read your number aloud over a
trusted channel and type the number the other person reads. Your number
stays at the top of the window on every tab until the other person has
typed it. Only a complete six-digit number is submitted, so a
partly typed one does not use up an attempt. If the other machine's announced
name is already used locally, the app asks for a distinct local name.

When no machine answers a code you typed, **Try again** gives your words back so
you can correct them.

At most one pairing runs at a time. Renaming or removing paired machines is
disabled while a pairing is in progress.

If you rename or replace a paired machine from the command line while the
app is open, restart the app and check the key under **Machines** before
reusing that name. The app can still display the previous machine while
the command line's updated peer book directs a new connection elsewhere.

### Send a file or folder

1. Open **Files → Send**. Drop one file or folder, or click **Choose file**
   or **Choose folder**. Put multiple items in a single folder first.
2. Select **One-time code** or a paired machine. You can also start from
   **Machines → Send…** to preselect a recipient.
3. Click **Create code** or **Send to NAME**. Changing the recipient keeps the
   item selected and waits for this final click.

When sending to someone else with a code, the app shows the six one-use words
in large monospace type with **Copy** (which clears the clipboard automatically
after two minutes), the remaining time, and the matching command-line hint
(`iroh-toolbox receive code:`). Both people exchange the 6-digit confirmation
number before transfer begins.

When sending to a paired machine, the transfer connects directly to that
machine's inbox without a code. If the other machine is not currently receiving
(or refuses the offer because of size or existing files), the transfer card
offers **Send with a code** to fall back immediately with the same item.

When a connection drops during a transfer, the card shows **Connection lost.
Reconnecting…** until the transfer continues or stops.

### Receive with a code

Open **Files → Receive**, type or paste the six words, check the destination
folder and click **Continue**. The app accepts a `code:` prefix and extra
spaces. It checks the words locally before connecting.

- After the 6-digit confirmation number succeeds, existing destination files or
  folders are listed before download begins. **Cancel** is the default button
  and **Enter** never triggers **Replace**.
- Stopping or losing a reception after download began keeps verified partial
  data and shows **Resume** and **Discard**, with the folder that holds it. The
  card stays until you choose one. Closing the app forgets the code while
  leaving the partial data on disk, so typing the same code with the same
  folder resumes later.
- Finished receptions show **Show in folder**, which reveals the item in your
  file manager without opening the received file.

### Receive from my machines (inbox)

Under **Files → Receive**, **Allow incoming files from my machines** starts
**Off** every time the app opens. The first time you enable it in a session,
choose a destination folder. The inbox accepts transfers from any paired
machine using the same rules as `iroh-toolbox receive --inbox`.

- One incoming transfer at a time, up to 1 GiB per offer. **Stop and turn off**
  on an incoming transfer stops it and the inbox together.
- Never replaces existing files (identical files are recognized and kept).
- Refuses top-level names starting with a dot.
- An address-takeover warning stays visible until dismissed. Use **Copy
  command** to copy `iroh-toolbox id rotate --address`. Run the command
  and pair again.

### Share with my machines (peer-to-peer fetch)

1. On the sharing machine, open **Files → Share**. Choose a file or folder,
   or keep the item you selected in **Send**.
2. Choose **One download** to stop after the first fetch, or **Until I stop
   sharing** to allow repeated downloads. Click **Start sharing** and keep the
   app open. You can share one item at a time.
3. On the receiving machine, open **Files → Receive → Fetch from a paired
   machine** and select the source, or use **Fetch…** next to its name in
   **Machines**. Check the destination folder and click **Fetch from NAME**.

Existing items require explicit **Replace** confirmation. Identical files are
recognized without overwriting. A stopped or interrupted fetch offers
**Resume** and **Discard**. For a fetch, confirming **Discard** removes all
partial downloads kept during this session for the same machine name and
destination folder. If you reassigned that name, this includes partial
downloads from the previous machine. Completed downloads offer **Show in
folder**.

### Diagnostics and benchmarks

To test the connection from a laptop to a desktop, open **Diag** on both.

1. On the desktop, turn on **Ping server** for latency or **Bench server**
   for throughput. Both switches start off and accept only paired machines.
   Leave the app open.
2. On the laptop, select the desktop under **Client**. Both local servers
   can stay off.
3. Choose 3, 5 or 10 pings and click **Ping** to see round-trip time and
   the connection route. To measure throughput, choose **Upload**,
   **Download** or **Both** and a size of 4, 16 or 64 MiB, then click **Bench**.
4. The first click on each test in a session shows a reminder naming the
   server to enable on the desktop. Confirm to run the test.
5. Read the result on the test's row. Open **Details** for individual ping
   times or the full throughput measurements.

**Check relay** tests registration with the configured relay independently.
It needs neither a paired machine nor a Ping or Bench server.

### Rename, remove and quit

- Use **Machines → Rename…** to change this machine's announced name.
- Under **Machines**, open **⋯** next to a paired machine to rename or remove
  it. Removing a machine blocks its next connection. Open sessions continue.
  **Cancel** is the default button and **Enter** never triggers **Remove**.
- Closing the window while idle (including an idle inbox or diagnostic servers
  with no active transfers or chat) stops background listeners silently and
  closes right away. If transfers, a pairing, a peer share or a chat are
  active, the app asks before stopping every active job (waiting up to 5
  seconds for clean shutdown).

## Settings and limits

The app stores non-secret preferences in `gui.toml` next to the machine
identity (last destination folder and window size only; never any code,
passphrase, key or token). A damaged `gui.toml` is ignored silently. The first
proposed destination defaults to your downloads folder when it exists; on Linux
its translated name is read from `user-dirs.dirs`.

The app uses the command line's default limits: 6-word codes, 300-second
pairing timeout, 3600-second transfer timeout, 10 GiB limit for code,
peer-fetch and chat receptions, and 1 GiB per offer for the inbox. A 10 GiB
transfer therefore needs about 24 Mbit/s for the whole hour; on a slower
connection, use the command line with a longer `--transfer-timeout`.

## What stays on the command line

TCP and HTTP tunnels (`tunnel tcp`, `tunnel http`), binary streams (`pipe`),
`--no-verify`, custom `--max-bytes`, `--hidden`, `--allow`, custom `--slot` /
`--port`, open ticket-based ping/bench servers, and key-management commands
(`id protect`, `id unprotect`, `id rotate`) remain command-line workflows. See
the [CLI reference](../reference/cli.md) and the
[security model](../reference/security.md#desktop-app).
