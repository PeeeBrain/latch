# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Security
- On Linux, a D-Bus message with an unknown header field can no longer cut Latch off from D-Bus (zbus 5.19.1, RUSTSEC-2026-0724).

## [0.3.7] - 2026-12-02

### Added
- Custom Fields: add labeled secrets such as access tokens to any Credential with "Add field". Details shows each one masked with its own Reveal and Copy, and Ctrl+K lists Copy “‹label›” for each. A Credential no longer needs a password if it has a Custom Field; Enter then copies its first field, and the footer names what Enter copies.
- Every editable secret (master password, Credential password, authenticator, Custom Field values, alias provider tokens) has an eye to show or hide what you typed. Ctrl/Cmd+Shift+H toggles the focused one. A shown secret hides again when you leave the field or switch away from Latch.

### Changed
- A Credential's username is optional.
- Vaults now save as version 3, which can hold Custom Fields (labeled secrets such as access tokens). Latch refuses to open a Vault from a newer version instead of risking its data. Builds before this one open version 3 Vaults but drop Custom Fields on their next save.

## [0.3.6] - 2026-11-15

### Added
- Settings > Start at login opens Latch minimized when you sign in, on Windows, macOS, and Linux. It is off by default.

### Fixed
- Clear displayed Credential drafts and the clipboard when the Session has already expired in a background operation.
- Keep unlock blocked after a failed update installation until the pending lock completes.
- Ignore older queued lock tasks after a later lock and unlock, so they cannot close the new Session.
- Clear the alias provider association when a Credential's generated username is replaced by hand.

## [0.3.5] - 2026-11-12

### Added
- Device-key unlock on Linux. Latch asks for your fingerprint through the desktop's polkit prompt, falling back to your login password, and keeps the key in the login keyring. The deb installs the required policy; AppImage users install it once (see README).

### Changed
- Breach checks reuse a network connection across Credentials, and full health reports analyze each password's strength once.

### Fixed
- On Linux, Latch draws its own window frame instead of getting a second title bar from the desktop (KDE).
- On Linux (Wayland), copying no longer reports "Clipboard unavailable" when it succeeded, and copied values clear after 30 seconds again.
- Ctrl+Space shows and hides Latch on Linux Wayland. Latch binds it through the desktop's GlobalShortcuts portal and raises its window with the desktop's activation token, falling back to KWin on KDE when no usable token is supplied, and Settings no longer claims a shortcut that never fires.

## [0.3.4] - 2026-10-24

### Changed
- On Windows, minimizing or closing Latch hides it to the tray instead of leaving a taskbar button. Open it again from the tray, Ctrl+Space, or by launching Latch again. Quit from the tray; Ctrl+Q now locks and hides Latch there.
- Quieter screens: unlock, setup, empty, and confirmation pages drop their large icon tiles, and a clean health check reads as plain text instead of a green badge.
- Edit page messages appear once, below the form in neutral text, instead of also in the footer and in amber for every message.

### Fixed
- Placeholder text and dark-mode primary button hover in the default colors now meet WCAG AA contrast.
- Update TLS certificate verification (rustls-webpki, webpki-roots) so update checks and favicons no longer trust distrusted intermediate certificates (RUSTSEC-2026-0381, RUSTSEC-2026-0382).

## [0.3.3] - 2026-10-20

### Changed
- Edit selected credential is now Ctrl/Cmd+Shift+E, freeing Ctrl/Cmd+E for global shortcuts.

### Fixed
- Ctrl+Left/Right (Option on macOS) jump by word in text fields, and add Shift to select. Password fields jump to the ends.
- The first Down in the actions menu moves to the next action instead of the one already highlighted.
- Keyboard focus returns to Latch after importing, applying, or leaving an appearance.
- Keep primary button labels and shortcuts legible across themes, using contrasting text for normal and hover backgrounds when the theme's button text color is too faint.
- Accept website domains such as `zara.com` when creating or editing credentials, adding HTTPS automatically so an existing website cannot block a title-only edit.
- Unfinished text composition in a hidden search field no longer silently blocks saving credentials. Unfinished form input now shows a message instead of ignoring Save.
- Give new and existing credentials a persistent Save credential button and Ctrl/Cmd+S shortcut, including when Alias or Generate has keyboard focus.
- Show credential save errors in full inside the form so they can be corrected without discarding changes.

## [0.3.2] - 2026-10-20

### Changed
- Update GPUI Kit to 0.7.3 and refresh native dependencies.
- Update the JWT library used by historical Vault compatibility tests and select its crypto backend explicitly.

### Fixed
- Rows, the back button, and footer links now show feedback the moment they are pressed.
- Credential initials stay legible on light themes.
- The credential details page no longer repaints every second unless a one-time code is counting down.

## [0.3.1] - 2026-10-18

### Changed
- Restore the original Latch logo for native app packages, Windows executables, and the tray.
- Move native CI and release packaging to Blacksmith runners.
- Support Apple Silicon macOS, Windows x64, and Linux x64; drop Intel macOS builds.
- Generate release changelogs from merged pull requests and preserve installation guidance.
- Remove the OpenCode workflow.

### Native release preparation
- Release 0.3.1 as the native GPUI release for Windows, macOS, and Linux.
- Replace Tauri release builds with tag-triggered native packaging, verified signatures, checksums, and a separate native updater feed.
- Require manual installation when moving from Tauri; migrate Google vaults in the previous app first.
- Remove the retired Tauri/React frontend, Bun tooling, OAuth configuration, and obsolete CI jobs.
- Keep Linux deb upgrades manual and restrict in-app updates to AppImage launches.

### Added
- Standard repository documentation (LICENSE, CONTRIBUTING.md, issue templates)
- Security audit improvements with cargo-binstall and frontend audit

### Changed
- Bumped version to 0.2.0

### Fixed
- Clipboard history retention for copied passwords
- Resolved console warnings across the frontend components
