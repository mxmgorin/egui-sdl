[![CI](https://github.com/mxmgorin/egui-sdl2/actions/workflows/ci.yml/badge.svg)](https://github.com/mxmgorin/egui-sdl2/actions)
[![egui-sdl2](https://img.shields.io/crates/v/egui-sdl2.svg?label=egui-sdl2)](https://crates.io/crates/egui-sdl2)
[![egui-sdl3](https://img.shields.io/crates/v/egui-sdl3.svg?label=egui-sdl3)](https://crates.io/crates/egui-sdl3)
[![License](https://img.shields.io/crates/l/egui-sdl2)](#license)

# egui-sdl

**[egui](https://github.com/emilk/egui) on SDL2 and SDL3: event handling plus software, OpenGL and WebGPU rendering behind one API.**

<p align="center"><img src="https://raw.githubusercontent.com/mxmgorin/egui-sdl2/main/assets/demo.gif" alt="egui-sdl2 demo" width="460"></p>

## Crates

| Crate | For | Docs |
| ----- | --- | ---- |
| [egui-sdl2](crates/egui-sdl2) | [sdl2](https://github.com/Rust-SDL2/rust-sdl2) | [docs.rs](https://docs.rs/egui-sdl2) |
| [egui-sdl3](crates/egui-sdl3) | [sdl3](https://github.com/vhspace/sdl3-rs) | [docs.rs](https://docs.rs/egui-sdl3) |
| [egui-sdl-core](crates/egui-sdl-core) | the two above; apps do not depend on it | [docs.rs](https://docs.rs/egui-sdl-core) |

Both bindings have the same API and the same `on_event` / `run` / `paint` loop.

## Rendering backends

| Feature | Default | Type | Renders with |
| ------- | ------- | ---- | ------------ |
| `canvas-backend` | yes | `EguiCanvas` | SDL's 2D renderer |
| `glow-backend` | yes | `EguiGlow` | OpenGL via [`glow`](https://crates.io/crates/glow) |
| `wgpu-backend` | no | `EguiWgpu` | WebGPU via [`wgpu`](https://github.com/gfx-rs/wgpu) |

`EguiWindow` owns the window and keeps the first renderer from a list that comes up, falling back to SDL's renderer where GL is missing:

```rust
let mut egui = egui_sdl3::EguiWindow::new( // or egui_sdl2
    &video,
    "Egui",
    (800, 600),
    |builder| { builder.resizable(); },
    &egui_sdl3::Renderer::FALLBACK_CHAIN, // GLES 3.0, then GL 3.2 core, then Canvas
)?;
loop {
    for event in event_pump.poll_iter() {
        egui.on_event(&event);
    }
    egui.run(|ctx: &egui::Context| {});
    egui.paint([0.1, 0.1, 0.1, 1.0]); // clears, paints and presents
}
```

## Examples

```sh
cargo run -p egui-sdl2 --example canvas      # also glow, wgpu, window
cargo run -p egui-sdl3 --example sdl3_canvas # also sdl3_glow, sdl3_wgpu, sdl3_window
```

The `wgpu` examples need `--features wgpu-backend`.

## Credits

| Project | Used for |
| ------- | -------- |
| [egui](https://github.com/emilk/egui) by Emil Ernerfeldt and contributors | The wgpu painter, adapted from `egui-wgpu`; `State` follows `egui-winit` |
| [rust-sdl2](https://github.com/Rust-SDL2/rust-sdl2), [sdl3-rs](https://github.com/vhspace/sdl3-rs) | SDL bindings |
| [abus-sh](https://github.com/abus-sh) | The first SDL3 port |

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
