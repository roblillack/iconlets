# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
While pre-1.0, the minor version is bumped for breaking changes.

<!-- next-header -->

## [Unreleased] - ReleaseDate

## [0.1.0] - 2026-12-04

First release.

### Added

- `Iconlet` runs a tiny Wayland status program as a minimized window,
  updating its title, icon and tooltip from a `Status` once per interval,
  aligned to the wall clock.
- Icons are set through `xdg-toplevel-icon-v1` at every size and output
  scale the compositor asks for.
- Where the compositor has `xx-iconlet-v1`, the window is declared an
  iconlet; otherwise it asks to be minimized after mapping and whenever
  activated, and to skip window switchers through `org_kde_plasma_shell`.
- `Iconlet::on_activate` responds to the user activating the icon
  (`xx-iconlet-v1` only).
- `Iconlet::parse_args` parses getopt-style options, with the standard `-w`
  and `-d display`.
- `Image`, a minimal ARGB image for porting X11 icons and dockapps: XPM
  loading (`from_xpm`, `from_xpm_with`, `include_xpm!`), `copy_area`,
  `blit`, `fill_rect`, `crop`, `scaled`, `premultiplied`, and text in the
  X11 `5x8` font.
- `parse_color` reads X11 color specifications.
- `iconlets::protocol`: client bindings for the draft `xx-iconlet-v1`
  protocol.

<!-- next-url -->
[Unreleased]: https://github.com/roblillack/iconlets/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/roblillack/iconlets/commits/v0.1.0
