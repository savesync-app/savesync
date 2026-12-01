<p align="center">
  <img src="web/public/logo.svg" width="88" alt="">
</p>

<h1 align="center">SaveSync</h1>

<p align="center">
  Cloud-Saves mit Versionsverlauf für alle deine Launcher und Emulatoren, auf deinem eigenen Server.<br>
  Steam · Eden · Lichii · Ryujinx · Hydra · AnkerGames · Recomps · RetroArch · Steam Deck
</p>

---

SaveSync findet die Spielstände auf deinen Geräten automatisch und hält sie überall aktuell. Jede Änderung
landet als **Checkpoint** auf deinem Server, so kommst du jederzeit zu einem älteren Stand zurück. Steckt
dasselbe Spiel in mehreren Emulatoren oder Launchern, wird daraus **ein Spiel mit einem Save**.

- **Server**: ein Docker-Container. Du wählst einen Ordner, in dem alle Saves liegen.
- **Web-Konsole**: Spiele-Bibliothek mit Covern, Checkpoint-Verlauf, Wiederherstellen, Geräte, Einstellungen.
- **Desktop-App**: nativ in Rust mit [Rune](https://github.com/anomalyco/rune) geschrieben. Läuft im Tray, synct im Hintergrund.
  → [savesync-desktop](https://github.com/savesync-app/savesync-desktop)
- **Steam Deck**: Decky-Plugin, synct beim Start und beim Beenden eines Spiels.
  → [savesync-decky](https://github.com/savesync-app/savesync-decky)
- **CLI-Agent** (`savesync`): für Linux-PCs, NAS-Boxen und Skripte.

## In drei Schritten eingerichtet

### 1. Server starten

```bash
git clone https://github.com/savesync-app/savesync && cd savesync
# In docker-compose.yml den Ordner für die Saves eintragen (Zeile mit ▶), dann:
docker compose up -d
```

Öffne `http://<dein-server>:7283`, wähle ein Passwort, fertig.

### 2. PC verbinden

[SaveSync-App](https://github.com/savesync-app/savesync-desktop/releases) starten → Serveradresse eingeben (z. B. `nas.local`, der Port wird automatisch ergänzt) → Pairing-Code
eingeben. Den Code findest du in der Web-Konsole unter **Devices → Add device**. Das Admin-Passwort funktioniert auch.

Danach sucht die App alle Saves, synct sie und läuft im Tray weiter. Unter **Settings** gibt es „Start with my computer“.

### 3. Steam Deck verbinden

[Decky Loader](https://decky.xyz) installieren → [`SaveSync-decky.zip`](https://github.com/savesync-app/savesync-decky/releases) über **Decky → Einstellungen → Entwickler →
Plugin aus ZIP installieren** einspielen → Plugin im Schnellzugriffsmenü öffnen → Adresse und Code eingeben.

> Die Desktop-App und das Plugin teilen sich auf einem Gerät die Konfiguration. Einmal verbinden reicht.

## Was SaveSync findet

| Quelle | Wo | Hinweise |
|---|---|---|
| **Steam** | alle Bibliotheken, nativ und Proton (`compatdata/<appid>/pfx`) | Speicherorte aus der [Ludusavi-Datenbank](https://github.com/mtkennerly/ludusavi-manifest) (≈ 21 500 Spiele). Spiele mit Steam Cloud laufen standardmäßig im Modus **Backup**. |
| **Steam Cloud** | `userdata/<user>/<appid>/remote` | Backup-Modus, damit SaveSync Steam nicht in die Quere kommt. |
| **Switch-Emulatoren** | Eden, Lichii, Eglantine, Citron, Sudachi, Suyu, Torzu, yuzu | `nand/user/save/…/<TitleID>`. Spieltitel und Cover kommen automatisch über die Title-ID. Auch EmuDeck- und Flatpak-Pfade. |
| **Ryujinx** | `bis/user/save/…` | Experimentell: Zuordnung über `ExtraData0`. |
| **Hydra, AnkerGames, Heroic, Lutris, Bottles, Wine** | AppData, Documents und Wine-Prefixes | Über die Ludusavi-Datenbank, egal welcher Launcher das Spiel installiert hat. Repacks mit Steam-Emulator (Goldberg, GSE, CODEX, RUNE, EMPRESS) landen im selben Save wie die Steam-Version. Bibliotheksordner kannst du in der App angeben, dann steht der Launcher dabei. |
| **Nicht-Steam-Spiele auf dem Deck** | Proton-Prefixes von Verknüpfungen | automatisch |
| **Recomps** (RecompLauncher-Katalog) | z. B. Zelda 64: Recompiled, Unleashed Recompiled | Tabelle in [`recomps.toml`](crates/savesync-core/src/adapters/recomps.toml). Eigene Einträge ergänzt du in `~/.config/savesync/recomps.toml`. |
| **RetroArch** | `saves/` (auch nach Core sortiert) | Bei Sortierung nach Core wird das System erkannt. |
| **Eigene Ordner** | beliebig | In der App unter **This device → Add folder**. Gleicher Titel und gleiches System auf allen Geräten bedeutet gleiches Spiel. |

## Cover

Jedes Spiel bekommt ein Cover, auch ohne API-Key. Der Server probiert der Reihe nach:

1. Steam-Bibliotheksbild (600 × 900), wenn die Steam-App-ID bekannt ist
2. SteamGridDB (nur mit `SAVESYNC_STEAMGRIDDB_KEY`)
3. das eShop-Icon bei Switch-Spielen
4. die Steam-Suche nach dem Titel (z. B. Hydra-, AnkerGames- und eigene Spiele)
5. Boxart aus [libretro-thumbnails](https://github.com/libretro-thumbnails) (N64, SNES, GameCube, PlayStation …, also Recomps und Emulatoren)
6. das Box-Art aus dem Wikipedia-Artikel des Spiels

Akzeptiert wird nur ein exakter Titeltreffer, damit kein Spiel das Cover eines anderen bekommt. Findet der Server gar
nichts, zeigen die Apps ein gestaltetes Cover mit dem Titel. Ein eigenes Bild setzt du in der Web-Konsole unter
**Spiel → Edit**.

## So funktioniert der Sync

**Ein Spiel, ein Save.** Jede Quelle hat Schlüssel wie `steam:1145360`, `switch:0100F2C0115B6000` oder
`title:n64:the legend of zelda majoras mask`. Quellen mit einem gemeinsamen Schlüssel sind dasselbe Spiel:

- Eden auf dem PC und Lichii auf dem Deck teilen sich denselben Switch-Save.
- Steam (Windows), Steam über Proton und ein Repack mit Goldberg-Emu teilen sich denselben Save.
- Taucht ein Spiel trotzdem doppelt auf, fügst du die beiden in der Web-Konsole mit **Merge** zusammen.

Pfade werden neutral gespeichert (`<winAppData>/Hades/…`), deshalb passt derselbe Save unter Windows, in einem
Proton-Prefix und unter Linux.

**Drei-Wege-Vergleich.** Für jede Quelle vergleicht SaveSync den lokalen Stand, den Stand beim letzten Sync und den
aktuellen Checkpoint auf dem Server:

| lokal geändert | Server geändert | Ergebnis |
|---|---|---|
| ja | nein | Upload als neuer Checkpoint |
| nein | ja | Download (nur im Modus **Sync**) |
| ja | ja | **Konflikt**: Der neuere Save gewinnt, der andere wird als „Conflict copy“-Checkpoint aufbewahrt. Es geht nichts verloren. |

Ein leerer Save-Ordner (frische Installation, gelöschter Prefix) überschreibt niemals einen Save auf dem Server.
Stattdessen wird der Server-Stand heruntergeladen.

**Wann gesynct wird:** einige Sekunden nachdem ein Spiel gespeichert hat (Ordner werden überwacht), alle 15 Minuten
(einstellbar), per Knopf und auf dem Deck beim Start und Ende jedes Spiels.

**Modi pro Quelle:** `Sync` (hoch und runter), `Backup` (nur hoch), `Off`.

## Checkpoints

Jede Änderung ist ein Checkpoint. Standardmäßig bleiben erhalten:

- die **letzten 3** Saves,
- zusätzlich der letzte Save jedes Tages der letzten **7 Tage**,
- und jeder Woche der letzten **4 Wochen**,
- dazu **angepinnte** Checkpoints (für immer), der aktuelle Stand und Konflikt-Kopien (30 Tage).

Die Regeln stellst du global in `docker-compose.yml` oder in der Web-Konsole ein, und pro Spiel lassen sie sich
überschreiben. Ein **Restore** macht einen alten Checkpoint wieder aktuell, und alle Geräte laden ihn beim nächsten Sync.
Der vorherige Stand bleibt dabei im Verlauf erhalten. Jeder Checkpoint lässt sich als ZIP herunterladen.

## Der Datenordner auf dem Server

```
savesync-data/
├── library/        aktueller Save jedes Spiels als normale Dateien (zum Stöbern und Kopieren)
├── blobs/          alle Checkpoints, dedupliziert und mit zstd komprimiert
├── covers/         Cover-Bilder
├── cache/          heruntergeladene Datenbanken (darf gelöscht werden)
├── savesync.db     Spiele, Checkpoints, Geräte, Einstellungen (SQLite)
└── README.txt
```

Ein Backup dieses Ordners sichert alles. Identische Dateien werden nur einmal gespeichert, deshalb kosten viele
Checkpoints kaum Platz.

## Konfiguration (Server)

| Variable | Standard | Bedeutung |
|---|---|---|
| `SAVESYNC_KEEP_LAST` / `_DAILY` / `_WEEKLY` | `3` / `7` / `4` | Checkpoint-Regeln (Startwert, in der Web-Konsole änderbar) |
| `PUID` / `PGID` | `1000` | Besitzer der Dateien im Datenordner |
| `SAVESYNC_ADMIN_PASSWORD` | – | setzt das Passwort und überspringt die Einrichtungsseite |
| `SAVESYNC_NAME` | `SaveSync` | Name des Servers in den Apps |
| `SAVESYNC_MIRROR` | `true` | Klartext-Kopie der aktuellen Saves in `library/` |
| `SAVESYNC_STEAMGRIDDB_KEY` | – | optional: Cover aus SteamGridDB bevorzugen ([kostenloser Key](https://www.steamgriddb.com/profile/preferences/api)) |
| `SAVESYNC_METADATA` | `true` | `false` schaltet alle Internet-Abfragen ab (Cover, Namen, Save-Datenbank) |
| `SAVESYNC_PORT` | `7283` | Port im Container |

Internet braucht der Server nur für Cover, Spielnamen (Steam, Switch-Titeldatenbank) und die Ludusavi-Datenbank, die
er einmal pro Woche lädt und an die Geräte verteilt. Deine Saves verlassen dein Netz nie.

## CLI

```bash
savesync pair nas.local ABC123     # verbinden (Code oder Admin-Passwort)
savesync scan                      # zeigt, was gefunden wird (ohne Netzwerk)
savesync sync                      # jetzt syncen
savesync daemon                    # im Hintergrund laufen lassen
savesync install-service           # als systemd-User-Dienst einrichten (Linux)
savesync add "Mein Spiel" ~/saves  # Ordner von Hand hinzufügen
savesync mode <quelle> backup      # sync | backup | off | default
```

## Projektaufbau

SaveSync besteht aus drei Repositories in der Organisation [savesync-app](https://github.com/savesync-app):

| Repository | Inhalt |
|---|---|
| **[savesync](https://github.com/savesync-app/savesync)** (dieses) | Server, Web-Konsole, CLI-Agent und `savesync-core` |
| [savesync-desktop](https://github.com/savesync-app/savesync-desktop) | Desktop-App (Rust + Rune) |
| [savesync-decky](https://github.com/savesync-app/savesync-decky) | Steam-Deck-Plugin (Decky Loader) |

```
crates/savesync-core     Modelle, Launcher-Adapter, Sync-Engine (geteilt von allen Clients)
crates/savesync-server   Server (axum, SQLite, Blob-Store, Retention, Cover)
crates/savesync-agent    CLI und Hintergrunddienst mit lokaler API (für das Deck-Plugin)
web                      Web-Konsole (Svelte 5)
```

Die Desktop-App bindet `savesync-core` als Git-Abhängigkeit von `main` ein, und das Deck-Plugin baut den Agent aus
diesem Repository. Wie du dabei deinen lokalen Stand verwendest, steht in den READMEs der beiden Repos.

Entwickeln:

```bash
cargo test --workspace                                   # Core und Server
SAVESYNC_DATA=./dev-data cargo run -p savesync-server    # Server auf :7283
(cd web && npm i && npm run dev)                         # Web-Konsole mit Proxy auf den Server
```

## Grenzen und Hinweise

- **Unterschiedliche Save-Formate** (z. B. RetroArch-`.srm` gegenüber dem Recomp-Save desselben Spiels) werden als
  ein Spiel mit gemeinsamem Verlauf geführt. Den Inhalt **konvertiert** SaveSync aber nicht: Jede Quelle bekommt ihre
  eigenen Dateien. Echte Übernahme gibt es zwischen gleichen Formaten (alle yuzu-Forks, Ryujinx, Steam, Proton, Steam-Emus).
- Die Recomp-Pfade in `recomps.toml` sind die bekannten Standardorte. Wenn ein Port woanders speichert, trag ihn dort ein.
- Ryujinx-Unterstützung ist experimentell. Neue Switch-Saves lassen sich nur in yuzu-Forks direkt anlegen. In Ryujinx muss
  das Spiel einmal gestartet worden sein.
- Hydra und AnkerGames werden über die Spieleordner zugeordnet. Die Saves selbst findet SaveSync unabhängig davon.

MIT-Lizenz.
