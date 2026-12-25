# 1. Native AppKit app written in Rust

Date: 2026-12-25 · State: accepted

## Context

MoonCapture lives in the menu bar for the whole day and records for hours. It needs a
status item, a menu, the system content picker and notifications. It needs no large
window in v0.1. The project is written in Rust.

## Decision

The app calls AppKit directly through the `objc2` crates. The logic behind the menu is
plain Rust in `mooncapture-core`, and the app only draws it.

## Alternatives

| Option | For | Against |
|---|---|---|
| **AppKit through `objc2`** | Smallest and lightest. Real system menus, so VoiceOver and the keyboard work. Bindings are generated from Apple's headers and type-check on Linux | Verbose. Mistakes with threads and memory are possible in `unsafe` code |
| Swift shell with a Rust core | Best documented way to write Mac apps | Two languages, two build systems and a hand-written border in the middle of the recording path |
| Tauri | Fast to build windows | A web view for a menu. More memory for an app that runs all day |
| GPUI, egui, iced | Pleasant Rust code for windows | They draw their own widgets. None gives a system menu, which is all we need |

## Consequences

- `unsafe` code is limited to two crates, and every use says why it is sound.
- A settings window, if one is needed later, can be AppKit too, or SwiftUI in a small
  helper. The state in `core` does not change for that.
