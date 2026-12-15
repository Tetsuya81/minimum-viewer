# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.14](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.13...v0.1.14) - 2026-12-15

### Fixed

- fall back to clipboard tools when the terminal write fails over SSH/Rex
- send yank through the terminal first inside Rex panes
- send yank through the terminal first over SSH and use both routes in tmux

## [0.1.13](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.12...v0.1.13) - 2026-12-05

### Fixed

- measure filter cursor offset in display columns
- anchor hidden cursor to filter input; skip when list has no interior
- park hidden cursor on selected row for keyboard-panning terminals

### Other

- merge to master directly after local test and codex review
- document CI policy in AGENTS.md
- run tests only on push to master

## [0.1.12](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.11...v0.1.12) - 2026-12-04

### Fixed

- fall back to OSC 52 locally and support tmux in yank

## [0.1.11](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.10...v0.1.11) - 2026-11-29

### Other

- コピーするパスをシェル用にエスケープし、引数パスを検証 ([#90](https://github.com/Tetsuya81/minimum-viewer/pull/90))

## [0.1.10](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.9...v0.1.10) - 2026-11-18

### Other

- drop the Ubuntu 26.04 container job
- add aggregate test job for the required status check
- run all jobs on GitHub-hosted runners

## [0.1.9](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.8...v0.1.9) - 2026-11-17

### Added

- try pbcopy before OSC 52 when yanking on Linux
- enable cd_on_quit by default
- expose mmv as a Nix flake package

### Other

- remove make install target
- add make install target

## [0.1.8](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.7...v0.1.8) - 2026-03-09

### Fixed

- suppress dead_code warnings for SSH/base64 helpers on macOS release

## [0.1.7](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.6...v0.1.7) - 2026-03-09

### Added

- add OSC 52 fallback for yank over SSH on Linux

## [0.1.6](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.5...v0.1.6) - 2026-03-05

### Added

- add reload command to refresh current directory

### Fixed

- preserve error status in reload command when directory read fails

## [0.1.5](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.4...v0.1.5) - 2026-03-02

### Fixed

- eliminate SHELL env var race condition in markdown/editor tests

## [0.1.4](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.3...v0.1.4) - 2026-03-02

### Fixed

- eliminate env var race condition in config tests

## [0.1.3](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.2...v0.1.3) - 2026-03-02

### Fixed

- fix ci.yml

### Other

- Fix ci.yml
- Change the OS used in CI from macOS to Linux
- add self-hosted runner compose template

## [0.1.2](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.1...v0.1.2) - 2026-03-01

### Added

- Add markdown viewer command

### Fixed

- Validate selection is a file before opening markdown viewer

## [0.1.1](https://github.com/Tetsuya81/minimum-viewer/compare/v0.1.0...v0.1.1) - 2026-02-26

### Added

- Add cp command for copying files and directories ([#55](https://github.com/Tetsuya81/minimum-viewer/pull/55))

### Other

- bump release-plz binary version for git_only support
- configure release-plz for private git-only versioning
- harden release-plz workflow permissions and action pinning
- Fix Wayland clipboard fallback to try xclip/xsel when wl-copy fails
- Add yank command to copy selected entry path to clipboard
- Fix space-in-path parsing and add env_lock for test stability
- Fix cd with no args to go to home directory and prefill path on Tab completion
- Fix
