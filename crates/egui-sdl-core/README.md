# egui-sdl-core

The SDL-version-independent core of [egui-sdl2](https://crates.io/crates/egui-sdl2)
and [egui-sdl3](https://crates.io/crates/egui-sdl3): egui input state, screen
rotation, and painter logic shared by the SDL bindings.

Apps use egui-sdl2 or egui-sdl3 rather than this crate directly.

## Features

| Feature | Enables |
| ------- | ------- |
| `links` | Opening clicked egui hyperlinks in a browser |
| `wgpu`  | The wgpu painter |

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
