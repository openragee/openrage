# or-gta6-interchange

GTA VI's drawables and animations out to the interchange scene a glTF carries, and a glTF's meshes and animations back in.

- `export` makes the scene of a drawable, a fragment or a dictionary entry, and carries its textures as images.
- `import` replaces a drawable's geometries from a scene, `import::geometry` one geometry from one primitive, and `model` a whole model with its lower levels of detail.
- `anim` replaces one animation of a clip dictionary from a glTF animation or from another dictionary.
- Tests: `just test-crate or-gta6-interchange`.
