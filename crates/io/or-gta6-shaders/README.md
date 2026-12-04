# or-gta6-shaders

Turns GTA VI's shader programs into naga IR, in Rust: the DXIL front end, the native-code front
end (`rdna`) and its binder, and the shading and frame passes translated for a renderer.

- Layer: io; `or-cli`, `or-shader-tool` and the app are its callers.
- Start at [src/lib.rs](src/lib.rs).
- Tests: `just test-crate or-gta6-shaders`.
- Reference: [Crate_Reference.md](../../../docs/reference/Crate_Reference.md#or-io).
