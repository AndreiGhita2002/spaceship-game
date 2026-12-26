# Spaceship Megastructure Coop Game

Isometric-style co-op roguelike: a crew flies an oversized spaceship through a megastructure.
Rust + raw wgpu (no Bevy), running natively and in the browser.

## Working rules (from Iulia)
- Commit whenever. Stay on `main` unless told otherwise. Do not make PRs.
- Do not make art unless asked. Use ugly placeholders: boxes, cylinders, flat colours.
- "Most things require multiple people" is a **design guideline**, not an in-game limit.
  Never hard-block a lone player from doing something.
- Any crew member can do any job; there are no fixed roles.
- Keep the web download small: generate as many assets as possible (textures, models, later sounds)
  from code at startup or in shaders, instead of shipping files.
- Parts of the ship will be curved later, both seen from above and towards the ceiling or floor. Do
  not assume flat or axis-aligned surfaces in new code.
- Intended look, for when real art starts: atmospheric, maybe pixelated and lowpoly. The ship is
  worn and ancient, mixing industrial and religious elements, or else biomechanical. Shaders are
  very welcome.

## Commands
- `cargo run`: native client
- `cd crates/client && trunk serve`: web client on http://127.0.0.1:8080
- `cargo test --workspace`: tests
- `cargo clippy --workspace --all-targets`: lints. Also check the web target with
  `cargo clippy -p client --target wasm32-unknown-unknown`

### Checking changes without playing
The native build can run scripted input and save screenshots with no window (`crates/client/src/cli.rs`,
`cargo run -- --help`). Prefer this to driving the browser:
```
cargo run -- --debug --run 'zoom:-25 wait:1' --screenshot /tmp/outside.png
cargo run -- --deck 1 --pos -2,6 --run 'aim:-60 W+D:0.5' --screenshot /tmp/out.png
cargo run -- --pos 2.6,4.2 --run 'aim:-90 2 click:1.5' --state
cargo run -- --pos 0,7.2 --run 'aim:90 E 2 W:3' --screenshot /tmp/helm.png
```
Still check the web build too when touching rendering, input or `app.rs`.
Chrome is stricter about WGSL than native: a shader that works natively can leave the web build black
(for example, it wants brackets when mixing `>>` and `&`).

## Architecture
- `crates/sim`: the whole game state and its rules. No rendering, IO, clocks or windowing.
- `crates/client`: window, input, wgpu renderer, HUD. Reads the sim, never mutates it except
  through `World::step`.

### Rules that keep multiplayer and saving possible
- All gameplay state lives in `World`, and `World` must stay serde round-trippable.
- State changes only through `World::step(inputs)`, one `PlayerInput` per player, at a fixed
  `TICK_RATE`. Never use frame time or wall time in the sim.
- Never assume a single player in the sim. "The local player" is a client concept.
- One-off things the client should show (shots, later sounds) are returned as `Event`s, not stored.
- Use `BTreeMap`, not `HashMap`, so iteration order is stable.
- The plan is one authoritative simulation, not lockstep: float maths may differ between machines.

### Coordinates
- Z is up, units are metres, angles are radians counter-clockwise.
- Everything aboard is in **ship-local** space: origin mid-ship, +Y is the bow. Crew physics
  never sees the ship move. `Ship::to_local` maps the outside world in.
- The renderer also works in ship-local space, so the outside moves around the ship.
- `ShipLayout::decks` runs from the top down: deck 0's floor is at z = 0, and more decks go on the
  end. Every entity and `Event` that has a position also has a `deck`. Walls, sight, shots and
  stations only work within one deck.
- Where crew can walk is the `NavMesh` (`nav.rs`, `World::nav`), not the walls or the visuals. It is
  made of convex polygons in 3D, of any shape and slope, which connect where their edges touch.
  Walking (`walk`), finding a way (`path`), the height of the floor and changing decks all use it.
  It is where the middle of a body can be, so it stays `AGENT_RADIUS` away from walls. Only
  `ShipLayout::nav_mesh` knows how to make it from the rectangles of the layout. See it with `--nav`.
  Sight, shots and the visuals still use the rectangles (`Block`), so curved walls need more there.
- `Stairs` are a slope covering the same area on two decks. Height comes from the navmesh, never from
  stored state, and the deck changes at the halfway point. Add them with `add_stairs`, which places
  the railings that stop people entering from the side.
- Space is 3D (`Ship::pos` is a `Vec3`) but flight is currently locked to the z = 0 plane. This is
  undecided, so do not bake 2D assumptions into anything outside `Ship::step`.

- The camera is turned 45 degrees, bow to the upper left (`CAMERA_YAW` in `scene.rs`), so the client rotates WASD to match the
  screen before sending it. The sim knows nothing about the camera.

### Stations, displays and flight
- A `Station` is used with E, by one person at a time (`World::operators`). While using it, number
  keys pick its mode instead of an item, and the user can't walk or shoot.
- Helm: fine mode, or cruise mode, where the throttle stays set after the pilot leaves. Piloting
  never changes the camera or what the pilot can see; they rely on the telemetry display.
- Radar (`radar.rs`): automatic, manual (narrower and further, where the user looks) or off. It works
  unattended. It casts level rays at three heights against the real surfaces, so the environment
  map shows shapes. Fixed things are remembered forever (`echoes`); moving things (`contacts`) are
  replaced each time the beam passes and fade in between. The map shows nothing else.
- Ship information belongs on in-world floor displays (`Display` in the sim, contents in the
  client's `displays.rs`), not in the HUD. They are hidden when out of sight and crew can stand on them.
- `World::columns` are obstacles, loaded from the biome: the ship collides with them, which adds to `Ship::damage`. Damage
  is only shown on the ship map so far. The towers from `megastructure.rs` are scenery below the ship.
- `World::debris` (`debris.rs`) drifts around the ship. Its shape is made in the sim (`Debris::parts`),
  so the renderer and the radar agree on it.
- Outside gameplay objects move and collide on the flight plane only, as circles, but should look 3D:
  give them height and let them turn in any direction.

### Vision
- `client/src/vision.rs` casts rays from the player into a 1D map (angle -> distance), and
  `scene.wgsl` tests each pixel against it.
- Each instance has a `Layer` saying what happens when it is out of sight: the ship goes dim,
  creatures disappear, and the outside depends on the `Unseen` setting: a flat colour, or dimmed like
  the ship, with moving things (`Layer::Drifting`) hidden. The colours belong to the biome (`palette`
  in `scene.rs`).
- Players see in every direction, so that they can follow what the rest of the crew is doing, but not
  through walls. The outside is dimmed where they can't see. The older versions are still settings
  (`--cone`, `--unseen flat`).
- Decks above the player are not drawn; they dissolve as you go down the stairs. Decks below are
  drawn dimmed and creatures on them are hidden.
- Hiding is only visual for now. A real server should avoid sending clients things they can't see.

- The debug setting (`--debug`, or the checkbox) shows everything. Walking through walls is
  `PlayerInput::noclip`, which a real server should ignore.

### Rendering
- Shaders: `common.wgsl` is added to the start of `scene.wgsl` and `dust.wgsl`, and `materials.wgsl`
  and `walls.wgsl` go in between for the scene.
- Passes: distance to the outside (small), dust (small), then the scene, which lays the dust over
  outside surfaces only. Dust is raymarched through noise made at startup (`noise.rs`), and
  stays below the flight plane so that it never hides gameplay objects. It is only visual.
- `Material` (`scene.rs`, numbers matched in `materials.wgsl`) is what an instance is made of. Each is a
  function that takes a `Spot` or parts of it and returns a `Surface`: colour, normal, reflection and glow. Add new ones to `SAMPLES`
  too: debug mode shows a sphere of each to port of the ship, all in the same light in every biome
  (`sample_light`). They are only visual. Look at them with `--debug --look -19,-1 --run 'zoom:-10'`. Reflections of a room only
  exist in that light, so metals look duller on the ship.
- `walls.wgsl` has the materials from Iulia's board of inspiration, shown in the four rows closest to the ship.
  Many are laid out on `Spot::at` (metres sideways and up). `spot_on_ball` provides that for the spheres; their
  patterns must repeat every 3 m to join up there. Peeling layers use `coat`.
- The ship is worn metal. The detail of materials comes from 3D noise, so it fits any shape. Only the plates need a position along the
  surface: curved meshes provide it (`Vertex::arc`), and the shader works it out for flat ones.
- Colours are written as they look on screen. `Layer::Glow` and `Layer::OutsideGlow` are not lit.
- Lights: at most `MAX_LIGHTS` ceiling lights (`Deck::lights`; only their light is drawn, like
  the ceiling they are invisible), whose shadows come from the same kind of
  map as the player's sight, and the closest `MAX_LIGHTS` lamps on the megastructure. The outside is
  meant to be dark apart from those lamps; the background light is a setting.

- `World::biome` picks the scenery (`--biome`, or the settings). The ship and debris are the same in
  all of them, but obstacles (`Biome::columns`, `Biome::wall`) belong to the biome. New ones need a `palette` in `scene.rs` and a number in `common.wgsl`.
  - Concrete: the ground detail, ceiling and shadows are all worked out in the shaders: `sunshine` in
    `common.wgsl` follows a point towards the sun and asks if the ceiling or the ship is in the way. The ceiling itself is never drawn.
  - Space: outside the megastructure, beside one of its walls. The wall is solid (`Biome::wall`) for the
    ship, debris and radar. `space_sunshine` works out the shadow of the ship. The wall is
    cut off below the ship when it would be between the camera and the ship.

### Git
- This repo uses SHA-256 object hashes, because the GitHub repo was created that way.

### Web limits
- Must work on the WebGL2 fallback: no compute shaders, no storage buffers.
- The HUD is egui (`hud.rs`). egui decides the wgpu version, so bump `wgpu`, `egui`, `egui-wgpu`
  and `egui-winit` together.
- `renderer.rs` draws into any texture; `gpu.rs` is only the window's surface.
- `.github/workflows/pages.yml` deploys the web build to GitHub Pages on every push to `main`.
