<p align="center">
  <img width="160" src="res/logo.svg" alt="SaveSync">
</p>

<h1 align="center">SaveSync</h1>

<h3 align="center">Cloud saves for every game.</h3>

<p align="center">
  Your saves from Steam, Switch emulators, recomps and repacks, on all your devices.<br>
  With a history on your own server.
</p>

<h5 align="center">
  <a href="#install">Install</a> |
  <a href="#how-to-use">How to use</a> |
  <a href="#is-it-safe">Is it safe?</a> |
  <a href="https://github.com/savesync-app/savesync/issues">Report a bug</a>
</h5>

<p align="center">
  <a href="https://ko-fi.com/felitendo"><img src="https://storage.ko-fi.com/cdn/kofi5.png?v=6" alt="Buy me a coffee on Ko-fi" height="48"></a>
</p>

<p align="center">
  <img src="res/screenshots/library.png" alt="The library in the web console: covers of 17 games from Steam, Switch emulators, recomps and RetroArch" width="720">
</p>

## Install

<details>
<summary><b>Server</b> (Docker)</summary>

Save this as `docker-compose.yml` and pick the folder for your saves:

```yaml
services:
  savesync:
    image: ghcr.io/savesync-app/savesync:latest
    restart: unless-stopped
    ports:
      - "7283:7283"
    volumes:
      - ./savesync-data:/data   # all saves and their history go here
```

```bash
docker compose up -d
```

Open `http://<your-server>:7283` and choose a password. All options are in
[docker-compose.yml](docker-compose.yml).

</details>

<details>
<summary><b>Behind a reverse proxy</b></summary>

Point the proxy at port 7283. The apps find SaveSync with or without https and follow redirects.
Two things matter:

- Allow big uploads (`client_max_body_size 0;` in nginx).
- Let `/api` through without a login page (Authelia, Authentik, …). The apps sign in on their own.

```nginx
location / {
    proxy_pass http://savesync:7283;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-Proto $scheme;
    client_max_body_size 0;
}
```

Caddy needs only `reverse_proxy savesync:7283`. Under a path like `/savesync`, set
`SAVESYNC_BASE_PATH: /savesync` (or strip the path in the proxy). `SAVESYNC_PUBLIC_URL` sets the
address by hand when the proxy sends no `X-Forwarded-*` headers.

</details>

<details>
<summary><b>PC</b>: Windows, Linux, macOS</summary>

Get the app from [savesync-desktop](https://github.com/savesync-app/savesync-desktop/releases).
It lives in the tray and syncs in the background.

</details>

<details>
<summary><b>Steam Deck</b></summary>

In desktop mode, install the [SaveSync app](https://github.com/savesync-app/savesync-desktop#install).
For Game Mode, install [Decky Loader](https://decky.xyz) and click **Settings → Game Mode →
Install** in the app. The plugin syncs when a game starts and closes, when the Deck starts and when
it wakes up.

</details>

<details>
<summary><b>Linux without a desktop</b>, a NAS</summary>

Get `savesync` from the [releases](https://github.com/savesync-app/savesync/releases), then:

```bash
savesync pair nas.local ABC123
savesync install-service
```

</details>

## How to use

In the web console, open **Devices** and click **Add device**. Type the address and the code into
the app or the Deck plugin. It finds your saves and keeps them in sync.

<p align="center">
  <img src="res/screenshots/add-device.png" alt="Add a device: a pairing code, the server address and the steps for PC, Steam Deck and the command line" width="620">
</p>

Every change is a checkpoint. Open a game to go back to an older save, pin one to keep it forever,
or download it as a ZIP.

<p align="center">
  <img src="res/screenshots/game.png" alt="Tears of the Kingdom: its checkpoints from the PC and the Steam Deck, a pinned one and a conflict copy, and where it is saved" width="720">
</p>

<details>
<summary>What it finds</summary>

| | |
|---|---|
| Steam | Every library, native and Proton. Games with Steam Cloud are backed up, not synced. |
| Switch | Eden, Lichii, Eglantine, Citron, Sudachi, Suyu, Torzu, yuzu, Ryujinx |
| Repacks | Hydra, AnkerGames, Heroic, Lutris, Bottles, Wine, non-Steam games on the Deck |
| Recomps | Zelda 64: Recompiled, Unleashed Recompiled, and more in [recomps.toml](crates/savesync-core/src/adapters/recomps.toml) |
| RetroArch | Save RAM, also when sorted by core |
| EmuDeck | Its emulators on SteamOS and Windows, also on an SD card: DuckStation, PCSX2, PPSSPP, RPCS3, Vita3K, shadPS4, Dolphin, Azahar, Xenia, melonDS, mGBA and more, with its Switch emulators and RetroArch |
| Anything else | Add a folder in the app |

Where PC games keep their saves comes from the
[Ludusavi manifest](https://github.com/mtkennerly/ludusavi-manifest).

</details>

<details>
<summary>One game, one save</summary>

The same game in Eden on your PC and in Lichii on your Deck shares one save. So do Steam, Proton
and a repack of the same game. If a game shows up twice, open it and click **Merge**.

Different formats are converted. Play Majora's Mask in Zelda 64: Recompiled on your PC and go on in
RetroArch on your Deck: SaveSync turns the recomp's save into RetroArch's `.srm` and back. This
works for N64 recomps and RetroArch's N64 cores (Mupen64Plus-Next, ParaLLEl). A Controller Pak in
the `.srm` stays as it is, and a fresh, empty save never replaces a real one.

When two devices change the same save, the newer one wins. The other one is kept as a conflict
copy, so nothing is lost.

</details>

<details>
<summary>Steam Cloud and GeForce Now</summary>

Played somewhere without SaveSync, like GeForce Now? Open **Settings**, click **Connect Steam** and
scan the QR code with the Steam app. Then the server checks Steam Cloud every 10 minutes. A newer
save there becomes a checkpoint, and your devices get it.

<p align="center">
  <img src="res/screenshots/steam-cloud.png" alt="Settings, Steam Cloud: connected, 6 games on this server in Steam Cloud, checked just now" width="620">
</p>

</details>

<details>
<summary>Sign in with Pocket ID</summary>

Open **Settings → Sign-in**. In [Pocket ID](https://pocket-id.org), add an OIDC client with the
callback URL shown there, then enter its address, client ID and secret. Name the button what you
like, for example "Felo ID". Any other OpenID Connect provider works too.

<p align="center">
  <img src="res/screenshots/sign-in.png" alt="Settings, Sign-in: the callback URL to copy into Pocket ID, the button name Felo ID, address, client ID, secret and who may sign in" width="620">
</p>

The sign-in page then has a **Sign in with Felo ID** button. After you signed in with it once,
you can turn the password off. `SAVESYNC_PASSWORD_LOGIN: "true"` turns it back on if your provider
is down.

<p align="center">
  <img src="res/screenshots/login.png" alt="The sign-in page: Sign in with Felo ID, or with the password" width="620">
</p>

</details>

<details>
<summary>Checkpoints and language</summary>

The server keeps the last 3 saves of every game, plus one a day for a week and one a week for a
month. Pinned checkpoints stay forever. Change it under **Settings**, or for one game.

SaveSync speaks English, German, Spanish, French, Italian and Portuguese (Brazil). The web console
takes the language of your browser, the app the one of your computer and the Deck plugin the one of
Steam. Change it under **Settings → Language**.

<p align="center">
  <img src="res/screenshots/settings.png" alt="Settings: the checkpoints to keep, the plain copy of current saves, the server name and the language" width="620">
</p>

</details>

<details>
<summary>The app on a PC</summary>

<p align="center">
  <img src="res/screenshots/desktop.png" alt="The SaveSync app on a PC: the same library, with a dot for the state of each game on this PC" width="720">
</p>

More in [savesync-desktop](https://github.com/savesync-app/savesync-desktop).

</details>

<details>
<summary>Activity</summary>

<p align="center">
  <img src="res/screenshots/activity.png" alt="The Activity page: uploads, downloads, conflicts and restores of all devices, by day" width="620">
</p>

</details>

<details>
<summary>In a terminal</summary>

| | |
|---|---|
| `savesync pair <server> <code>` | Connect this device. The admin password works too. |
| `savesync sync` | Sync now. |
| `savesync scan` | List the saves it finds. |
| `savesync daemon` | Keep syncing in the background. |
| `savesync install-service` | Start it with your session (Linux). |
| `savesync add <title> <folder>` | Add a folder. |
| `savesync mode <source> backup` | `sync`, `backup` or `off` for one save. |

</details>

## Is it safe?

Your saves never leave your network. The server only goes online for covers, game names and the
list of save locations. `SAVESYNC_METADATA: "false"` turns that off.

Sign-in with a provider uses PKCE, and the server checks the ID token's signature, issuer,
audience, expiry and nonce. Only the people or groups you allow get in.

If you connect Steam, the server also reads your Steam Cloud. It never sees your Steam password.
It keeps the sign-in from the Steam app in the data folder and never shows it, not even in the web
console. **Disconnect** forgets it.

A sync never deletes anything on the server. Old saves stay as checkpoints until the cleanup
removes them, and an empty save folder never replaces a save.

To back up everything, back up the data folder. `library` in it holds a plain copy of every
current save.

The server speaks plain HTTP. To reach it over the internet, put it behind a reverse proxy with
HTTPS or a VPN such as Tailscale. Behind HTTPS, the sign-in cookie is only sent over HTTPS.

## More

<details>
<summary>How it works</summary>

| | |
|---|---|
| `savesync-server` | The server. Keeps checkpoints, covers and devices in the data folder. |
| `savesync` | Finds the saves on a device and syncs them. The Deck plugin runs it too. |
| [savesync-desktop](https://github.com/savesync-app/savesync-desktop) | The app for PCs, drawn with Rune. |
| [savesync-decky](https://github.com/savesync-app/savesync-decky) | The Steam Deck plugin. |

Each file is stored once, compressed, under its hash. So many checkpoints take little space.

Every game gets a portrait cover, the same in every app: from Steam, the RecompLauncher catalog,
Wikipedia or libretro-thumbnails, and from SteamGridDB with `SAVESYNC_STEAMGRIDDB_KEY`. When only
a square or wide picture exists, the server cuts it to 2:3 and looks again every week.

</details>

<details>
<summary>Translations</summary>

The texts of the web console and the app are in
[`crates/savesync-core/locales`](crates/savesync-core/locales), one file per language with the
English text as the key. The Deck plugin has its own in `savesync-decky`. A new text needs a line
in every file: `npm run check` in `web` and `cargo test` say which ones are missing.

</details>

<details>
<summary>Build from source</summary>

```bash
(cd web && npm ci && npm run build)
cargo build --release
SAVESYNC_WEB=web/dist ./target/release/savesync-server
```

Needs Rust 1.88 or newer and Node 22. Or build the image: `docker build -t savesync .`

</details>

## Credits

- [Ludusavi manifest](https://github.com/mtkennerly/ludusavi-manifest): where PC games keep their saves.
- [RecompLauncher](https://recomplauncher.com): covers of the games in its catalog.
- [libretro-thumbnails](https://github.com/libretro-thumbnails): box art for retro games.
- [titledb](https://github.com/blawar/titledb): Switch game names and icons.
- [Rune](https://github.com/anomalyco/rune): the desktop app.

MIT.
