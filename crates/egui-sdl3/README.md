[![CI](https://github.com/mxmgorin/egui-sdl2/actions/workflows/ci.yml/badge.svg)](https://github.com/mxmgorin/egui-sdl2/actions)
[![Documentation](https://docs.rs/egui-sdl3/badge.svg)](https://docs.rs/egui-sdl3)
[![crates.io](https://img.shields.io/crates/v/egui-sdl3.svg)](https://crates.io/crates/egui-sdl3)
[![License](https://img.shields.io/crates/l/egui-sdl3)](#license)

# egui-sdl3

**[egui](https://github.com/emilk/egui) on [SDL3](https://github.com/vhspace/sdl3-rs): SDL3 event handling plus software, OpenGL and WebGPU rendering.**

The SDL3 sibling of [egui-sdl2](https://crates.io/crates/egui-sdl2), with the same `on_event` / `run` / `paint` loop.

## Features

| Feature | Default | Enables |
| ------- | ------- | ------- |
| `canvas-backend` | yes | Rendering via SDL's 2D renderer (`EguiCanvas`) |
| `glow-backend` | yes | OpenGL rendering via [`glow`](https://crates.io/crates/glow) (`EguiGlow`) |
| `wgpu-backend` | no | WebGPU rendering via [`wgpu`](https://github.com/gfx-rs/wgpu) (`EguiWgpu`) |
| `links` | yes | Opening clicked egui hyperlinks in a browser |
| `default_fonts` | yes | egui's bundled fonts |
| `sdl3-*` | no | The `sdl3` crate's feature of the same name, e.g. `sdl3-ttf` |
| `sdl3-bundled` | no | Building SDL3 from source (the `sdl3` crate's `build-from-source`) |
| `sdl3-use-pkgconfig` | no | Finding SDL3 via pkg-config (the `sdl3` crate's `use-pkg-config`) |

Both `egui` and `sdl3` are re-exported.

## Usage

```rust
let sdl = sdl3::init().unwrap();
let video = sdl.video().unwrap();
let window = video.window("Egui SDL3", 800, 600).opengl().build().unwrap();
let gl_context = window.gl_create_context().unwrap();
window.gl_make_current(&gl_context).unwrap();
let gl = std::sync::Arc::new(unsafe {
    glow::Context::from_loader_function(|name| {
        video
            .gl_get_proc_address(name)
            .map_or(std::ptr::null(), |f| f as *const std::ffi::c_void)
    })
});
let mut egui = egui_sdl3::EguiGlow::new(&window, gl, None, false);
let mut event_pump = sdl.event_pump().unwrap();
loop {
    for event in event_pump.poll_iter() {
        egui.on_event(&window, &event);
    }
    egui.run(|ctx: &egui::Context| {});
    egui.clear([0.1, 0.1, 0.1, 1.0]);
    egui.paint();
    window.gl_swap_window();
}
```

For event handling only, use [`State`](https://docs.rs/egui-sdl3/latest/egui_sdl3/state/index.html).
Build windows with `high_pixel_density()` for full resolution on high-DPI screens.

Examples are in [examples/](https://github.com/mxmgorin/egui-sdl2/tree/main/crates/egui-sdl3/examples/):

```sh
cargo run -p egui-sdl3 --example sdl3_canvas
cargo run -p egui-sdl3 --example sdl3_glow
cargo run -p egui-sdl3 --example sdl3_wgpu --features wgpu-backend
```

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
