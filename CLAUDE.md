# CLAUDE.md

## Style

- Keep everything short: replies, explanations, comments, docs.
- Use simple English: short sentences, common words.
- Avoid em dashes (—). Do not just swap them for "-" either. Rewrite the sentence instead, for
  example with a comma, a colon, brackets or two sentences.

## Commits

- English only.
- Conventional Commits prefix: `feat:`, `fix:`, `chore:`, `docs:`, `refactor:`, `ci:`, `build:`.
- Subject as short as possible. Imperative, lowercase, no trailing period.
- Body only when something genuinely cannot be inferred from the diff.
- Never add `Co-Authored-By`, "Generated with" or any other AI attribution to commits or PR descriptions.
- Do not commit or push before I have checked the changes locally and said they are fine. Then
  commit and push. Several attempts at the same thing make one commit, and attempts that did not
  work make none. Different things done in one session get a commit each. This also goes for
  releases and tags.

## Layout

A cargo workspace. SaveSync is three repositories in the `savesync-app` org: this one,
`savesync-desktop` (the app for PCs) and `savesync-decky` (the Steam Deck plugin).

- `crates/savesync-core`: what every part shares: the types of the API, the launcher adapters that
  find saves, the sync engine. The desktop app takes it from `main` of this repository.
  `convert.rs` turns one save format into another (N64 recomp `.bin` and RetroArch `.srm`). Every
  format there comes from the emulator's or runtime's source code, never from a guess.
- `crates/savesync-core/locales`: the translations of the web console and the desktop app
  (`i18n.rs`). The English text is the key, `{name}` a placeholder, a text with a number has `one`
  and `other`. `messages.json` lists what the server and the engine write in English, with their
  parts as placeholders, so the apps can translate it. A new text needs a line in every language
  file. Never change an old entry of `messages.json`: old log lines still use it.
- `crates/savesync-server`: the server: API, SQLite, blob store, checkpoints, covers, Steam Cloud.
  Every cover it keeps is 2:3 (`covers.rs`), so the apps only ever fill a 2:3 card with it.
- `crates/savesync-agent`: the `savesync` command and its background service. The Deck plugin runs it.
- `web`: the web console (Svelte 5). Its colours and type are the same as in the desktop app.
- `Dockerfile`, `docker`, `docker-compose.yml`: the server image.

## Releases

Releases look like the ones of big projects such as Immich. `.github/release-notes.sh <tag>` builds
the notes: the entry from `CHANGELOG.md` (welcome and highlights), a support section, every commit
since the last release sorted by its prefix (`feat`, `fix`, `docs`, ...) with author and link, and
the full changelog link. So commit subjects end up in public: keep them clear.

1. Read `git log <last tag>..HEAD` and pick the version: only fixes → patch, something new → minor,
   something that breaks or needs the user to act → major.
2. Bump the version and add the entry at the top of `CHANGELOG.md`, in one commit (`chore: 1.4.0`).
3. Push, then push the tag: `git tag v1.4.0 && git push origin main v1.4.0`. The `build` workflow
   builds the image and the `savesync` command and creates the release. It stops before building
   when the entry is missing.
4. Tag this repository first: the Deck plugin takes the agent from the same tag.

A minor or major release (has `### Highlights`, gets a heading and the support section):

```markdown
## v1.4.0

_2026-09-24_

Welcome to SaveSync `v1.4.0`! One or two sentences on what this release is about.

<p align="center">
  <img width="480" alt="What the picture shows" src="https://raw.githubusercontent.com/savesync-app/savesync/v1.4.0/<path>">
</p>

### 🚨 Breaking changes

- Only if there are any: what changed, and what the user has to do.

### Highlights

- First highlight, a few words
- Second highlight
```

A picture under the welcome is optional. To show a screen, use a real screenshot of it running,
in English. Never a text copy of the screen. The same goes for the README. The highlights stay a
plain list: no heading or text per highlight, the list of commits explains the rest.

A patch release is just a sentence or two, for example: "A small patch. Covers of Switch games
load again." The list of commits follows on its own.

- Write for users: what they notice, not how the code does it. Friendly and simple.
- Commands and settings they type go in backticks, buttons and labels in bold.
- To change an old release: edit its entry, commit, then
  `gh release edit <tag> --title <tag> --notes "$(.github/release-notes.sh <tag>)"`.

## README

- New UI (a page, a dialog, a setting) gets a screenshot in the README, next to the text about it.
  Like for releases: a real screenshot of it running, in English.
- When a screen changes, take its screenshot again. The README never shows an old one.
- Screenshots of the web console: a server with demo data (real covers, several devices), the
  page at 1440 × 900 with twice the pixel density, scaled to 1600 px wide, in `res/screenshots`.

## Testing

Never test against the real setup: the saves, the agent config in `~/.config/savesync` and a real
server belong to the user.

- `cargo test --workspace`, and `npm run check` in `web`. Both fail when a text has no translation.
- A test server: `SAVESYNC_DATA=DIR SAVESYNC_PORT=PORT SAVESYNC_WEB=web/dist SAVESYNC_ADMIN_PASSWORD=x
  cargo run -p savesync-server`. `SAVESYNC_METADATA=false` keeps it offline.
- Sign-in with a provider: never against a real one. `crates/savesync-server/src/oidc/tests.rs` has
  a fake Pocket ID that signs ID tokens with a key made in the test.
- Steam Cloud: never with a real Steam account. `SAVESYNC_STEAM_BASE=URL` points the server at a
  fake Steam; `crates/savesync-server/src/steam/tests.rs` has one.
- A test device: run `savesync` with `HOME=DIR` (a fake home with fake save folders) and
  `SAVESYNC_HOME=DIR` (its own config and state). Two of them against one server test sync,
  conflicts and restores end to end.
- The image: `docker build -t savesync:dev .`, then run it with a data folder in a temp dir.
