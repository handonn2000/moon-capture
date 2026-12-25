# 1. Native AppKit app written in Rust

Date: 2026-12-25 · State: accepted

## Context

MoonCapture lives in the menu bar for the whole day and records for hours. It needs a
status item with a panel and a menu, the system content picker, notifications and a small
settings window. It should look like a part of macOS, which since version 26 means Liquid
Glass. The project is written in Rust.

## Decision

The app calls AppKit directly through the `objc2` crates and uses the controls of the
system. The logic behind the panel and the menu is plain Rust in `mooncapture-core`, and
the app only draws it.

## Alternatives

| Option | For | Against |
|---|---|---|
| **AppKit through `objc2`** | Smallest and lightest. Real system controls, so Liquid Glass, VoiceOver and the keyboard come with them. Bindings are generated from Apple's headers and type-check on Linux | Verbose. Mistakes with threads and memory are possible in `unsafe` code |
| Swift shell with a Rust core | Best documented way to write Mac apps | Two languages, two build systems and a hand-written border in the middle of the recording path |
| Tauri | Fast to build windows | A web view for a menu. More memory for an app that runs all day |
| GPUI, egui, iced | Pleasant Rust code for windows | They draw their own controls, so glass, contrast settings and VoiceOver would all be imitations |

## Consequences

- `unsafe` code is limited to two crates, and every use says why it is sound.
- Popovers, menus, switches and buttons get Liquid Glass from the system when the app is
  built with the SDK of macOS 26 or newer
  ([Adopting Liquid Glass](https://developer.apple.com/documentation/technologyoverviews/adopting-liquid-glass)).
  Release builds therefore use the newest Xcode. On macOS 15 the same code shows the older
  materials.
- Layout is written in code, without Interface Builder.
