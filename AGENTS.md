# Spaceship Megastructure Coop Game

Isometric-style co-op roguelike: a crew flies an oversized spaceship through a megastructure.
Rust + raw wgpu (no Bevy), running natively and in the browser.

## Working rules (from Iulia)
- Commit whenever. Stay on `main` unless told otherwise. Do not make PRs.
- Do not make art unless asked. Use ugly placeholders: boxes, cylinders, flat colours.
- "Most things require multiple people" is a **design guideline**, not an in-game limit.
  Never hard-block a lone player from doing something.
- Any crew member can do any job; there are no fixed roles.
- Test on the native build. Only run the web version right before pushing, and then always do.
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
- `cargo run -p server`: server without a window, on 127.0.0.1:7777. Join with
  `cargo run -- --connect 127.0.0.1:7777`, or in the browser with `?server=ws://127.0.0.1:7777`
- `cargo run -- --host 127.0.0.1:7777`: play and let others join
- `cargo test --workspace`: tests
- `cargo clippy --workspace --all-targets`: lints. Also check the web target with
  `cargo clippy -p client --target wasm32-unknown-unknown`

### Checking changes without playing
The native build can run scripted input and save screenshots with no window (`crates/client/src/cli.rs`,
`cargo run -- --help`). Prefer this to driving the browser:
```
cargo run -- --debug --run 'zoom:-25 wait:1' --screenshot /tmp/outside.png
cargo run -- --deck 1 --pos -2,6 --run 'aim:-60 W+D:0.5' --screenshot /tmp/out.png
cargo run -- --pos 2.6,4.2 --run 'mouse:head 3 wait:0.5 click:1' --video /tmp/rifle.mp4
cargo run -- --pos -0.75,-1.6 --run 'aim:90 F 2 W:3 D:1 E:1 camera:1' --screenshot /tmp/helm.png
cargo run -- --deck 1 --pos 4.8,4.3 --run 'aim:0 F wait:1.5 W+D:1' --screenshot /tmp/hatch.png
cargo run -- --outside --pos -4.75,-20 --senses --run 'aim:-90 3 C+S+D:1' --screenshot /tmp/maze.png
cargo run -- --pos 5.4,-5.1 --run 'wreck:200 wait:0.3 W+D:1.2 wait:1.4' --video /tmp/fall.mp4
```
Chrome is stricter about WGSL than native: a shader that works natively can leave the web build black
(for example, it wants brackets when mixing `>>` and `&`).

## Architecture
- `crates/engine`: what any game would need: the ECS (`ecs.rs`) and networking (`net`). Knows nothing
  about spaceships.
- `crates/sim`: the whole game state and its rules. No rendering, IO, clocks or windowing.
- `crates/render`: the wgpu renderer with its shaders, and what turns a `World` into a `Scene`. The game and the floorplan editor share it,
  so it knows nothing about windows, input, sound or the HUD. Whoever uses it fills a `Picture`.
- `crates/client`: window, input, HUD, sound. Reads the sim, never mutates it except
  through `World::step`.
- `crates/server`: a small program that only runs the server.

### Rules that keep multiplayer and saving possible
- All gameplay state lives in `World`, and `World` must stay serde round-trippable.
- State changes only through `World::step(inputs)`, one `PlayerInput` per player, at a fixed
  `TICK_RATE`. Never use frame time or wall time in the sim.
- Never assume a single player in the sim. "The local player" is a client concept.
- Ticks are counted in `u64` and never start again, so don't turn them into `f32` directly: subtract first, or use
  `clock` in `game.rs` for decoration. Otherwise things stop moving once a server has run for days.
- One-off things the client should show (shots, later sounds) are returned as `Event`s, not stored.
- Use `BTreeMap`, not `HashMap`, so iteration order is stable.
- The plan is one authoritative simulation, not lockstep: float maths may differ between machines.

### Entities
- `World::entities` holds a `Store` for each kind of component. They are listed in `entities.rs`, together
  with which ones make up a ship, a person and so on. What happens in a tick is in `systems.rs`.
- To add a component: make the struct, add it to `components!` and to `whole_components!`. Saving and
  sending then work by themselves. Only write a `Component` by hand if it is too big to send whole
  every time it changes, like `Radar`.
- Stores are sorted by entity, so the order is the same everywhere. Go over several with
  `(&mut a, &b).join()`.
- Floors, walls and navmeshes (`Structure`) never change and are shared. Only the `Layout` is saved and sent, and the rest is
  made from it (`Plan`). Things that change, like hatches and engines, are entities of their own, and how healthy walls are is in `Walls`.

### Networking
- There is always a server (`engine::net::Server`), also when playing alone: then it runs inside the
  client. Clients send one `PlayerInput` per tick, and get what changed 20 times a second.
- Clients predict: they run the same `World::step`, and redo their latest inputs whenever the real
  state arrives. So `step` must depend on nothing but the world and the inputs. `Game` slides things
  to where the server says they are.
- `World::caused_by` says whose input caused an event. That player shows it at once, and the others when the
  server tells them.
- Never trust what comes from a client: `PlayerInput::sanitised`, and `World::restrict` for cheats.
- One-off things like shots come as `Event`s, once to everyone. See `everyone_is_told_once_about_every_shot`.
- Bump `World::PROTOCOL` when old clients would misunderstand a new server.
- There is no encryption or password. Servers listen only to the same computer unless told otherwise.
- `deploy/` hosts the server with Docker and Tailscale; read its README. Pushing to `main` publishes the web version and
  the server image, which hosts fetch by themselves.
- Versions look like 0.1.0000, and the second number is the major version (`version` in `Cargo.toml`, where it is 0.1.0).
  Only when that goes up is there a new release with programs for Windows and Mac, which replaces the old one.
  Iulia decides when. The server is usually newer than those programs, so bumping `PROTOCOL` matters.
- `crates/server/tests/together.rs` plays with two clients over real sockets.

### Keys
- `keybinds.rs` in the client has every `Action` of players, which keys and buttons do it by default, and names for both. Nothing else may
  name a key: read `Input` by action (`holds`, `take`), and write prompts with `Keybinds::prompt` and `Keybinds::name`. The sim and `render` only
  know actions. To add one, add a line to `actions!`. Slots also go into `Action::SLOTS`.
- Interacting is F, everywhere. The same key can do several things if they never work at the same time (`Group`), like walking and strafing.
- They are in `Settings::keybinds`, ready to be saved and changed, but there is no window for that yet.
- Scripts (`--run`) press keys, not actions.

### Coordinates and frames
- Z is up, units are metres, angles are radians counter-clockwise.
- Everything that moves with people on it has a `Frame`: every ship, and also the surfaces outside,
  which stand still. A `Place` is on one of them, relative to its frame, so nobody aboard notices the ship move.
  Convert with `Frame::to_local`, `to_world` and `seen_from`. For ships, the origin is mid-ship and
  +Y is the bow.
- There can be any number of ships. Never assume that there is only one.
- `World::walk` steps from one frame to another where the floors meet: over the ramp of an open `Hatch`. Then the
  place and the facing are converted, and from then on people move with the new one.
- Things that belong to a ship, like the screen shaking, must only affect people whose `Place::on` is
  that ship. Events say which one.
- The renderer works in the space of whatever the local player stands on (`Picture::base`), with the
  heights of the world. Ships and surfaces are added in their own space with `Scene::within`, and the shader moves
  them, so their materials stay attached.
- `Layout::decks` runs from the top down: deck 0's floor is at z = 0, and more decks go on the
  end. Every entity and `Event` that has a position also has a `deck`. Sight, shots and noises are in 3D and don't care
  about decks (see Lines). Only using things, like stations, needs the same level (`World::same_level`).
- Where crew can walk is the `NavMesh` (`nav.rs`, `Structure::nav`), not the walls or the visuals. It is
  made of convex polygons in 3D, of any shape and slope, which connect where their edges touch.
  Walking (`walk`), finding a way (`path`), the height of the floor and changing decks all use it.
  It is where the middle of a body can be, so it stays `AGENT_RADIUS` away from walls. Only
  `Layout::nav_mesh` knows how to make it from the layout. See it with `--nav`.
  Ships can have any size (`tests/huge.rs`), so don't add limits on how many walls or rooms there are, and keep in mind that some have thousands.
  Polygons can have `gates`, and can only be walked on while all of them are open. Each hatch and each segment of
  wall is one, which opens when it is destroyed (`World::gates`).
  Walls and clutter are `Block`s, which are rectangles turned any way (`Slat`). Ask `Space` about them (see Lines): those of the `Layout`
  don't know about damage.
- `Stairs` are a slope covering the same area on two decks. Ladders are `Stairs` too (`StairsKind`): very steep, and climbed slowly (`Stairs::fastest`). Height comes from the navmesh, never from
  stored state, and the deck changes at the halfway point. There are no railings:
  from below nobody gets in at the side, and from above people fall in.
- `NavMesh::ledges` are where a floor ends with nothing in the way: holes, and all around the outside. Whoever moves over one falls
  (`World::advance`), onto the highest floor below. Outside they fly freely (`Phase::Lost`) until they get to a floor of anything
  (`World::land`), or else into the abyss, which kills them, and whatever they carry or lose there is gone. Falling more
  than `HARD_LANDING` knocks them down. Walking along an edge is safe, and NPCs only fall when they are thrown. Severed parts
  don't fall yet. When falling inside, `Place` is already on the floor below, and `Body::height` is how far it still is. Outside,
  `Place` stays on what they left, and `Body::height` goes below 0. The camera follows both (`Game::lift`), but not jumps.
- `PlayerInput::respawn` gives a player a new body, dead or not. It is in the settings, and `respawn` in scripts.
- Space is 3D (`Frame::pos` is a `Vec3`) but flight is currently locked to the z = 0 plane. This is
  undecided, so do not bake 2D assumptions into anything outside `Ship::step`.

- The camera is usually turned 45 degrees, bow to the upper left (`CAMERA_YAW` in `scene.rs`), but players can turn it: with Q and E (at the helm those
  turn the ship), or dragging with the middle button. A middle click turns it back. `Orbit` in the client knows where it is (`turn:90` in scripts). So never assume an angle: use
  `Orbit::yaw`, or `Viewer::yaw` in the renderer, where texts on floors flip over instead of being upside down.
  The client rotates walking to match the screen before sending it. The sim knows nothing about the camera.

- `Zoom` (`zoom.rs` in the client) is how far the camera is away. With "Wide view" in the settings (`--wide 40`), which is a trial and off by default, it also sees
  a wider angle the further players zoom out, from `CAMERA_FOV` up to what the slider says. It is from closer then, so everything has more depth. So that nobody gets an
  advantage, they can zoom out less far: the picture never reaches more than `ALLOWANCE` further than the usual one on the player's own level. Debug mode still
  zooms out further, and climbing has the usual angle.

### Walls, machines and damage
- A ship is described by its floor plan (`Layout`), and everything drawn is made from that. The hull is `Layout::outline`, any convex
  shape. Walls are cut into `Segment`s of about 1.5 m, which can be bent. For the sim they are straight, and only the
  drawing is round. `Deck::wall` makes walls along any line.
- Each segment is whole, damaged at half of its health (`Segment::holes`: people see and shoot through, but don't fit), or
  destroyed. The numbers of segments count through all decks, in `Walls`, as gates and in `Target::Segment`.
- Things like engines and the battery are entities with a `Machine`. A new one is a `MachineKind`, its place in the layout, and a look in
  `Scene::add_machine`. What it does depends on `World::working`: engines push less, and lights flicker. Never make it 0, so
  that nobody is stranded.
- Everything with health has armour, bodies too (`PartPlan::armour`): each hit does its damage minus the armour (`after_armour`).
  The pistol must stay below the armour of everything on ships, so that it is safe indoors. The test
  `only_the_pistol_is_safe_to_use_indoors` checks that. The rifle damages walls and the shotgun most.
- `World::damage` is the only way to hurt walls and machines, and `World::crash` does it for collisions. The wrench repairs both, also
  what is destroyed, and through walls, so nobody has to go out to the engines, but not
  through floors.
- TODO: find a good reason to go outside for repairs. Iulia wants repairs from inside to stay complete (100%), so it must be something else.
- Torn walls are only drawn that way: `tear` in `scene.wgsl` cuts them along noise, and destroyed ones leave stubs on neighbours that still
  stand. Walls are hollow boxes, drawn from both sides (`walls_pipeline`). If there are real models later, they have to
  provide the same: metres along the wall and up (`on_wall`).
- Try it with `wreck:100` in a script, or in the settings in debug mode.

### Floorplans and decorations
- A `Floorplan` (`floorplan.rs`) is what people write, in code or with the editor: the hull, rooms, openings, mounts on the hull and stairs.
  `Floorplan::build(seed)` makes a `Layout` from it. The walls are always the same, but the seed decides what the rooms are, from their weighted
  `Choice`s, and where things in them go. Ships always get what they `needs`. It is meant for ships of enemies as well, and the player's ship
  should use it with a fixed seed. For now that is still `Layout::demo`. Try others with `--floorplan freighter --ship-seed 2`, or a file.
- Ships are files in `res/ships`. The freighter (`Floorplan::demo`) is one of them.
- Hatches and doors get narrower where their wall is too short, down to 1.5 m and 1.2 m (`Opening::fitted`). The file keeps how wide they should be.
- Doorways on ships have doors that slide open by themselves (`Deck::doors`), for everyone alive who is close, enemies too. See Doors.
- `shipwright.rs` finds the walls: along the hull and around rooms, with shared ones only once. Curved edges have a `bend`, and rooms along
  the hull must have the same corners and bends there. `Floorplan::problem` finds mistakes.
- `furnish.rs` fills rooms by their `RoomKind`. It must work in rooms of any shape. Ships where something can't be reached are tried again.
  `RoomKind::EmptySystem` is for systems that players will install while they play. So far it is only a name for an empty room.
  A new kind of room needs an entry there, in `RoomKind::finish` and in `recipe` in `decor.rs`.
- Whatever is enclosed by walls and isn't a room is a corridor (`corridors.rs`), and so are rooms without any choice. The first ones are worked
  out from the walls and never saved. In a `Deck` they come after the rooms of the floorplan, which keep their numbers. The editor shows them fainter.
- `Fitting`s (`DeckPlan::fittings`) are stations, displays, batteries and life support placed by hand. Rooms are either generated or
  `RoomPlan::handmade`: `furnish.rs` only puts lights into those. The editor makes rooms handmade when such a thing is placed in them. A seat or display for a turret needs that turret. `Prop`s that are lockers get
  their station by themselves. Displays can't be turned freely, as they are a `Rect`.
- `Finish` is what a room is made of. Where rooms share a wall, the stronger `WallKind` wins. Those change health, but not armour.
- A `WallChoice` without a kind is no wall: nothing is built there, but it still separates two rooms (`Floorplan::open_walls`). Only inside, never in the hull.
- Later, players will change what is in rooms, but not the walls. So each room is filled with random numbers of its own.
- Any side of any segment of wall, and the floor of any room, can have a `Material` (`DeckPlan::materials`, `RoomPlan::floor`). That is only how it
  looks: how strong a wall is comes from its `WallKind`. Without one it is worn metal.
- Camera screens are an `OpeningKind::Screen`, bound to a camera among the mounts by its number. Several can show the same one.
- `Floorplan::walls` makes only the walls, which is quick, and `start_building` builds a ship in small parts, for the editor.
- In debug mode, the settings have a button that adds a ship from a file (`ship_file.rs`), as `ship:FILE` does in scripts. It goes through
  `PlayerInput::new_ship`, and `World::place_for` finds a free place close to the player.
- The game and the editor share `sim` and `render`, and must not depend on each other. Check with `cargo tree`.
  "Floorplan editor" in the settings opens it (`open_editor.rs`): the program `editor` in the folder of the game, or `editor/` of the site in a new tab.
- Files (`floorplan_file.rs`, feature `files`) have a version. **After changing what is saved, raise `VERSION` and add an upgrade.**
- Decorations (`decor.rs` in `render`) are pipes, vents and so on. The sim doesn't know them: every client makes the same ones from
  `Layout::seed`, and shows as many as the `Detail` setting says (`--detail high`). Less detail is always a part of more. They must stay thin and never
  look like cover, so that nobody gets an advantage by switching them off. Those on damaged walls disappear.
  They have a buffer of their own, which is only sent when something changes, and are not drawn through screens.

### Doors
- Everything that opens is an entity with a `Door` (`doors.rs` in the sim), and its `DoorKind` says what it is: `Hatch`es and `Automatic` doors of ships, and
  `Street` doors (see Sectors). They share how they move (`doors` in `systems.rs`), what is in the way of sight, bullets, noises and light meanwhile
  (`Door::solid`), and who keeps them from closing (`Door::passage`). Put new kinds there as well.
- People open hatches and street doors with F, and can't walk through before (`Door::gate`). Automatic ones open so early that nobody notices
  (`automatic_doors`), and are never in the way of walking, so they aren't in the navmesh. Nothing damages doors yet.

### Climbing
- `Body::climb` (`climb.rs`) is someone who holds on to the hull of what their `Place` is on. `Climb::z` is the height of their feet and the
  truth, and `Body::height` follows from it, so that whatever adds it to the floor just works. `Body::is_overboard` is for all who
  are on no floor. `hold` finds where to hang, on
  `Layout::outline` and on the large machines outside, so any shape works. Thrusters and turrets are climbed over.
- People get out by crouching while they walk over an edge, and anything they walk against from outside. Falling, a new press on crouch
  close to the hull does it. Jumping lets go. Limbs only change how fast it goes, and NPCs don't climb.
- TODO: figure out the vision cone while climbing: what people see who hang on the hull and face the wall. For now it is like anywhere else outside.
- `PlayerInput::climb` is along the wall and up, because the camera turns towards the wall (`Orbit`), down to `CLIMB_ANGLE`.
- When a ship hits something, `World::shake_off` throws people off its hull, towards the side that was hit. How hard depends on the crash and how
  close it was. Crouching braces against slow ones, and those on the other side are only pressed against the hull.
- Safety gear (`rope.rs`) is worn by whoever has a `Rope`, and is on a number key of its own until it is an item (`World::has_gear`). Everything
  else is automatic: hooks are left behind every few metres and at corners, collected on the way back, and gone on any floor. At the end of the rope the
  oldest ones come out, so that it moves along. Nobody can untie while they hang on it. Try crashes with `--cruise 45`. Those who
  fall hang on the last one (`Rope::caught`), and winch themselves up. A hook comes out when its segment is destroyed. All of it is in the
  space of the ship, so flying doesn't swing anyone.
- People get onto the roof at the top of the wall (`World::climb_over`), and back by crouching at the rim. See Roofs.
- `hanging.rs` has the poses, also for hanging on a rope, from `BodyPlan::climbing`. Ropes are drawn by `ropes.rs`. Climbers have a lamp, as it is dark outside (`LAMP` in `game.rs`).

### Roofs
- `Layout::roof` (`roof.rs` in the sim) describes the roof of a ship: how the hull goes on inwards from its rim (`RoofEdge`), raised parts and
  items. The rim is the outline of the hull at `DECK_HEIGHT`. Surfaces outside have none.
- `Structure::roof` is its shape on that hull: flat, convex faces, and `RoofShape::at` for the height and direction of any place. The faces of one part
  share their corners. All but upright ones are gentle enough to walk on by default (`RoofFace::is_walkable`), but but nothing but people and shots collides with roofs.
- They come from the `Floorplan`. `Roof::problems` finds what is wrong with them and where, also for the editor.
- Items on roofs are placeholders in `roof.rs` of the renderer (`Scene::add_roof_item`), and so are the thin plates all over them, which are
  decorations.
- `Roof::idea` makes one up from the hull and a seed. The editor suggests those.
- `roof_handles.rs` has the arrows in the picture of the game.
- People walk on it (`roof_walk.rs`). It is a level of its own: `Place::deck` is `Layout::ROOF`, which is no index into `Layout::decks`, so use
  `get`. Its floor is in the navmesh, apart from `is_connected`, and stays `AGENT_RADIUS` away from what is higher. It has no
  `NavMesh::ledges`: `World::over_roof_edge` finds the edges, because people can stand right at them.
- Jumping against something on it climbs onto or over it (`World::climb_up`), so nobody gets stuck. Walking off a raised part climbs down
  by itself (`World::scramble`), and over the rim people fall. Nobody falls through a roof (`Plan::floor_below`).
- To those on it, the ship is closed, and it is as dangerous as the rest of the outside. People on the roof and those inside, or on the
  walls below, see and shoot each other when nothing is in between: the rim and the curve hide whoever is further back.
  Try it with `--deck roof`.
- In the editor the roof is open while `ShipView::roof` is set. Its tools are in `roof.rs` of the editor, and the changes in `roof_plan.rs`,
  which also makes them on the other side of the ship.
- Roofs must never depend on what rooms became, or they would show it from outside. They have no damage.
- `roof.rs` in `render` draws the faces with wedges: about 320 for the usual roof, in every frame where a ship is closed. Its shadow is that of a box as
  high as the roof is on average (`RoofShape::average`), and roofs cast none on themselves.

### Outer ways
- `OuterWay` (`outer.rs`) is rungs or stairs on the hull, from one deck up to the next one or the roof, in `Floorplan::outer_ways` and in the
  `Layout`. `OuterShape` is where it is, for walking, drawing and the editor. Looks are placeholders (`Scene::add_outer_way`).
- Rungs are as fast as ladders and easier to hold on to in a crash (`World::is_on_rungs`). The rest of the hull can still be climbed.
- People grab rungs without crouching: by walking against them or over an edge beside them, also from the roof, and from further away by jumping or falling
  towards them (`World::is_at_rungs`). Ladders inside are grabbed from any side in the same way (`World::grab_ladder`), but without getting
  out onto the hull (`Climb::inside`). How far that reaches is at the start of `climb.rs`. After walking off the roof, keys do nothing until they are let go
  (`Game::off_roof`), or people would climb right back up.
- Stairs are slopes in the navmesh, only along straight walls. Their ends connect to other stairs and to ramps on the same wall within a few metres.
  People don't walk over their railing (`World::is_held_by_railing`), but jump, climb or are thrown over it. They are part of the
  shell of the ship, but don't stop shots or climbers, and have no damage.
- On them and on the roof people are outside (`World::is_outside_ship`): it is as dangerous, and the ship is closed to them.
- `Floorplan::outer_problems` finds overlaps with machines and openings. Those can't be built. The editor can flip and mirror them.
- `freighter` has both kinds, and the usual ship has rungs astern of the hatch.

### Bodies
- A `BodyPlan` (`body.rs`) describes a kind of body as data: a tree of parts with joints, bones, health and a
  `Role`, and `Stance`s: how it moves with so many legs left. `creatures.rs` has the plans. A new creature is a new
  function there plus `World::add_npc`. **Never check in code which creature something is**; add to the plan instead.
  `BodyPlan::problem` finds mistakes, so add new ones to the test `bodies_are_described_correctly`.
- Every body has `Anatomy` (its plan, shared, never changes), `Parts` (health of each part, or `None` if it is gone), `Body`
  (facing, speed, jumping, crouching) and `Feet`. Someone is dead when a vital part has no health (`World::alive`).
- Animation is procedural and belongs to the sim: `limbs.rs` decides when each foot steps and to where, and `World::pose`
  (`pose.rs`) works out all bones from the state. So shots hit what is drawn, on every machine, and only the start of each
  step is sent. The client (`bodies.rs`) only smooths it and adds things that don't matter, like breathing.
- Lost limbs make things harder, never impossible: `Item::hands` says how many a tool needs. Guns still shoot with fewer, but wobble
  around the cursor (`World::wobble`) and are never accurate. Crawling needs a free arm (`World::hands_full`), so people without
  legs must put things away first. The first slot (`HANDS`) is always empty for that.
- What comes off is an entity with a `Piece`, and the same `Anatomy` and `Parts` as a body. Interact to pick it up, and
  again to attach it to someone who misses such a part, or put it down. It has no `Place` while carried (`Crew::carrying`).
- Jumping doesn't get anyone over anything yet.
- While moving, groups of limbs step in turns (`Body::cycle`). A limb stands while the body moves by `Stance::stride`, and then is
  in the air for `step_time`; at speed both feet leave the floor for a moment. Limbs in the air keep aiming for where they will be
  needed. The hips (`Body::hips`) turn towards where someone walks, apart from where they look, and people take a moment to
  reach their speed (`BodyPlan::accel`). The legs follow the body, but steps push it a little (`Stance::push`, `World::footing`):
  faster after pushing off, and less control while no foot is on the floor.
- Pictures can't show whether movement looks right. Record it: `--no-hud --run '...' --video out.mp4` (needs ffmpeg), and try numbers without
  building with `--tune stances/0/stride=0.4`. The tests `legs_stay_close_to_the_body_and_never_jump` and
  `limbs_take_turns_at_any_speed_and_frame_rate` measure the steps.
- `World::knock_down` throws anyone to the floor, for blasts and the like. They fly, slide, lie and get up (`Tumble`), on their belly or
  back, and have no control until it ends (`World::in_control`). Lunging, by crouching in a jump, uses it too. `World::tumbling` in
  `pose.rs` animates all of it for any body, from `BodyPlan::prone`. Try it with `knock:180` in a script, or in the settings in debug mode.
- Test with `part:left-leg` in a script, or in the settings in debug mode. The same again puts it back. `--body spider` plays as
  another creature. New ones must be in `creatures::ALL`.

### Lines
- `space.rs` answers what is between two points, for everything in the world: `World::space(&frame)`, with points relative to that frame, and
  then `is_clear`, `cast` or `floors`. There is no other way, and it has no special cases for decks or the roof. Use it for anything new.
- A `Line` says what for: walls with holes, windows, low walls, stairs and hatches stop some lines and not others. Stairs only stop bullets, and
  ladders nothing. Surfaces outside are solid, and floors and roofs thin.
- Streets (`Burrow`) are dug into `Obstacle`s. Those don't stop lines where there is a street, which has walls, a floor and a ceiling of its own
  (`Piece::is_in_street`, `cast_ceiling`). The cursor ignores the ceiling, as it isn't drawn.
- Doors in streets are looked up in a grid of their own (`Tunnels::raycast_doors`), by where they can get to while they open. What is in the
  way right now comes from `Door::solid`.
- What never changes is in a grid (`Solids`, in the `Plan` of each ship and surface), so nothing is built for it in a tick. Making a `Space` is
  cheap, but share it between many questions.
- People are seen from the eyes to the head, chest and shins (`World::has_in_sight`). `World::could_see` is that for the client: players see
  whoever could see them, by the same rules. `sighting.rs` decides it once for each body, and `Instance::wear` tells the shader
  (`ON_OTHER_LEVEL`), since the map of `vision.rs` only knows the player's own level.

### Enemies
- An enemy is a person with `Crew` (without a player, for the gun), `Npc` (where it patrols) and `Mind`: `World::add_guard`. While its
  `Mood` is calm, it does what every `Npc` does. Otherwise `minds.rs` makes a `PlayerInput` for it, so it walks and shoots by the same
  rules as players. It doesn't fall over edges, open hatches, climb or jump, but follows everywhere that one can walk.
- Everyone without a player gets around with `World::way` (`ways.rs`): on any floor, over stairs, ladders and roofs, and between ships and
  surfaces wherever `World::walk` steps over, like on ramps. Ships move, so those places (`Crossing`) are worked out whenever somebody
  plans, and never saved. Each corner of a `Route` is a `Place`, on whatever that is on. Decks change halfway up stairs, so never
  compare them to find out if someone is close: use `World::is_near`.
- Without a way, enemies go to a place that they can reach and from where they would see the other one, and others stroll around where
  they are, for example when the ship has left with them. Only every third tick is for planning, a different one for each person.
  `how_long_planning_takes` in `tests/ways.rs` and `how_long_ticks_take` in `tests/timing.rs` and `tests/enemies.rs` print how slow it is.
- They may only use what they sensed (`Mind::suspect` and so on), never where players really are. The test
  `enemies_guess_where_someone_went_from_what_they_saw` checks that. `Senses` belong to the `BodyPlan`.
- Seeing: in a cone, with nothing in between, and it takes a moment to notice someone (`Mind::notice`). `BlockKind::Cover` is a low wall:
  it hides whoever is low (`World::is_low`: crouching, crawling, or small), and those who stand shoot over it.
- Hearing: `minds::listen` tells them about every `Noise` (see Noises). Enemies go to where the noise was,
  so bullets that hit a wall distract them, and shots of other enemies tell them where the player is.
- Out of sight, they imagine that someone goes on the same way and around corners (`World::imagine`), go there, and then wander
  from place to place, rather those that they can't see (`hideout`), looking to both sides. After `WANDER` seconds without news they are calm
  again, and walk back to their posts (`Npc::patrol`).
- How dangerous they are is up to Iulia. Those numbers are at the start of `minds.rs`.
  `cargo test -p sim --test enemies -- --ignored --nocapture` prints how long players survive.
- See all of it with `--senses`, or in the settings: what they see (as low as the player is now), where they hear the player walk, and where they think
  the player is (purple). White is from where the player hears someone run.
- `maze.rs` makes the maze at the stern end of the platform from the seed of the world. Enemies that died stay dead until the biome changes.
- They see, shoot and hear between floors like everyone (see Lines). Someone far up or down takes longer to notice (`STEEP`). Without a way to
  the suspect, they keep watching from below (`Mind::watched`), from places where they would see them (`World::would_see`).
  `how_dangerous_the_roof_is` in `tests/ways.rs` prints from how far away they notice people on the roof, and how long those survive.
- Put one somewhere for pictures with `--enemy roof:6.2,-1` or `--enemy outside:-3.5,-5`.

### Factions and NPC ships
- Everyone who takes sides has a `Faction` (`factions.rs`), and ships too. Players are one like any other, so never ask whether someone is a
  player to find out if they are an enemy: use `World::is_hostile`. Who is hostile to whom is a placeholder.
- Stations only work for the faction of their ship (`World::may_use`), or for everyone if it has none. Whether people may take over ships is
  undecided, and nothing else depends on it: `STATIONS_LOCKED` switches it off.
- A ship with a `Captain` (`captains.rs`) does things by itself. That is no person, but what its crew agreed on. It has `orders`, which are `Goal`s, the
  most important first. `World::goals` adds those that follow from how things are, like repairs and intruders.
- Twice a second, goals become `Job`s, and each goes to whoever fits best (`World::assign`): importance, minus the way there, plus a bonus for who already
  does it. The numbers are at the start of `captains.rs`. Each goal claims what it needs and the first one gets it, so `GoTo` before `Fight` is a ship that
  defends itself while it travels, and the other way round it hunts.
- Everyone in the crew has a `Duty` (`duties.rs`): the job and the way there. They use stations through `systems::operate`, with a `PlayerInput`, so
  damage, dead pilots and occupied seats need no special cases. When they see or hear enemies, `minds.rs` takes over until they are calm. Those at stations
  only report what they hear.
- The crew has radios: what one of them knows about intruders, all do (`Captain::alarm`). Only some go and look.
- **Whenever players get a new system on ships, add it for NPCs**: a `Job` in `World::jobs` if someone has to go there, and what they do in `at_station` in `duties.rs`.
- Clone printers bring back dead crew of their own ship. Without one they stay dead.
- No player close: `Captain::is_coarse`. Then the crew moves twice a second along the same routes (`World::leap`), without steps, and arrives at
  the same time. Everything else stays the same. It depends on all players, as clients predict it.
- `autopilot.rs` steers, with the same controls as players, around what is in the way.
- Stubs, marked with TODO: gunners sit there but never shoot, `Scavenge` only flies close, nobody gets a `Fight` by themselves because radars don't show ships,
  ships fly through each other, routes through tunnels, and fights that nobody sees. No sector has NPC ships yet.
- Try it with `cargo run -- --debug --npc-ship -30,0:-30,80`, and `--state` prints what captains and crews are up to. The tests are in `tests/crews.rs`.

### Noises
- `noises.rs` in the sim says what makes a `Noise`, where, in which direction and how far it reaches: `World::noise_of` for `Event`s, and
  `World::steps`. Nothing is stored. `World::hears` decides who hears it, the same for enemies and players: less far through walls, and
  much less with each floor, whatever really is in between. Steps are quieter when slower, and almost silent when crouching.
- `Game::notice` plays every noise, and draws those that the player hears and can't see, with `heard.rs`. Hard, harsh noises are kiki:
  spikes that jump out and jitter. Soft, dull ones are buba: round waves that swell. It is a number, so anything in between works. With a
  direction (`Noise::dir`) they are a fan, like chips from a wall, and otherwise they go all around, like steps. The louder, the larger.
  Noises from other floors are drawn on the player's own. The shapes are in `heard_shape` in `scene.wgsl`.
- To add a noise: a `NoiseKind`, where it comes from in `World::noise_of`, and a line in `Voice::of` with its sound, volume, shape and colour.
  Enemies then hear it too.

### Guns
- `guns.rs` has everything, and the numbers of each `Gun`. A new gun is an `Item` with a `Gun`, and a look and a sound in the client.
- Players send the line that the cursor covers (`Sight`), not where they want to hit. The sim makes a circle around what is
  under it (`World::aim`), picks a random place in the circle for each bullet, looks what is there from the camera, and shoots
  from the gun towards that. So the server decides about accuracy, and the HUD draws the same circle. Without a `Sight`, as for
  creatures and tests, the line is straight ahead from the gun with `PlayerInput::slope`.
- The circle is an angle, so it is larger further away. `Shooting::unsteady` widens it: walking, jumping, tumbling and shots add to
  it, and `steady` takes it away gradually, faster for those who crouch and stand still. Missing hands widen it for good.
- `Bullet`s are entities that need time to arrive. They fly straight, so only their start is sent. They hit whatever is in the way
  by then: bodies, walls, floors, and clutter that is as high as they fly, which makes it cover.
  They go through holes, open hatches and stairwells, and `on` and `deck` of `Event::Hit` say what they hit.
- With the cursor on a floor, people aim as high above it as they hold their gun above their own (`World::look_along`), so about at the chest of whoever
  stands there: level on the same floor, and down from a roof. Inside, pointing at a floor further down that the gun can't reach shoots level
  instead. Ships are closed for the cursor of those outside (`World::open_deck`).
  Whatever is more than three floors above or below someone's feet (`FAR_FLOORS`) doesn't count: then they aim level.
- Shooting up works only with the cursor right on someone, which is hard with this camera. So **nothing that is generated may need it**: no enemies, or
  anything else to shoot at, on floors above those where players come from. Put them level or lower. The test `enemies_never_start_above_players`
  checks the sectors; extend it with every new kind of structure.
- In the sim bullets start in the middle of the shooter, so guns can't reach through walls. The client draws them from the muzzle
  (`held.rs`), which it finds as the front of the item's `Model`, so new models only have to point along +X and be held at the
  origin. Guns snap to the path of the bullet when they shoot.
- Randomness comes from the number of shots someone made, not from the tick, so that clients predict it correctly.
- There is no limit yet to how often guns can be reloaded.
- Where players can't see (`sighting.rs` in the client), shots and impacts are drawn as noises (see Noises).
  Everything else about them stays hidden.
- Holes, sparks, blood and flashes are only in the client (`effects.rs`). Flashes are real lights with shadows for a moment.

### Sounds
- `sounds.rs` makes all sounds from code when the game starts. They are placeholders. `Game` decides what is heard (`Playing`),
  and `Speaker` plays it: with `cpal`, or with Web Audio in browsers. Save them with `--sounds FOLDER`; `--video` records them too.

### The floorplan editor
- `cargo run -p editor -- FILE` (`crates/editor`) edits `Floorplan` files. `freighter` as the file is the example. In browsers:
  `cd crates/editor && trunk serve`, on http://127.0.0.1:8081. `pages.yml` puts it into `editor/` next to the game. Look at
  it without a window with `--screenshot PNG`, or `PICTURES=folder cargo test -p editor -- --ignored pictures`.
- `document.rs` has everything that changes a floorplan, `geometry.rs` the bent edges, and `problems.rs` finds all mistakes, where the
  game only finds the first. None of them know about egui. `tests.rs` uses the whole editor with a pretended mouse (`headless.rs`).
- Anything may change `Document::plan` directly. `Document::settle` makes one step to undo of it, once the mouse is let go.
- A new field needs a widget in `panels.rs`. A new kind of thing on decks needs an `ObjectId`, and the compiler then says where.
- What belongs into certain rooms (`Fitting::room`) is offered on the right while such a room is open (`Editor::furniture`), and everything else on the left.
- Screens are bound to cameras by number. Change numbers only with `document::renumber`, so that screens stay with their camera.
- Before a click, `Editor::canvas` places the thing in a copy of the floorplan, and draws only that with `Brush::object`, faintly. So new tools get a
  preview once `place` and `Brush::object` know them. R turns it (`Editor::turns`).
- "In game" (`ship_view.rs`) shows the ship with the renderer of the game, in a world where nothing happens. It sees everything, like the debug
  setting. "Full brightness" there is `Picture::full_bright`, which the game never uses. The eye must be above whatever should be drawn over the ship, like the roof, or the shader leaves it out (`outside_visibility`).
- The game and the editor only share `sim` and `render`. `PICTURES=folder cargo test -p editor -- --ignored pictures` saves pictures of both.
- "Ships" opens those in `res/ships`. Without that folder, like in browsers, they are those from when the editor was built (`build.rs`).
- Buttons at the top are `Command`s. On a Mac those for files, undoing and the view are in the menu bar of the system instead (`menu_bar.rs`). Shortcuts there
  become the same key in `Editor::shortcuts`, because the menu bar takes the key away from the window.
- `files.rs` is the interface for files: `desktop.rs` has folders, and `browser.rs` picking, downloads, and a copy of unsaved work in `localStorage`.
- `materials.rs` paints segments of walls, which come from `Floorplan::walls`. After every
  change to walls or openings, `refit` gives the new segments what was there before, in the same step to undo (`Editor::fit_materials`).
- `evaluation.rs` builds the ship in parts, one attempt in each frame, because browsers have no threads. The preview and the list of problems use the
  result. It starts after each change, or only on demand. The editor has no rules of its own about what ships are like.

### Stations, displays and flight
- A `Station` is used by interacting (F), by one person at a time (`Station::user`). While using it, number
  keys pick its mode instead of an item, and the user can't walk, jump or shoot.
- Helm: a ship can have several, and what their pilots do is added up. Fine mode, or cruise mode, where the throttle stays set after the pilot leaves. Piloting
  never changes the camera or what the pilot can see; they rely on the telemetry display.
- W/S thrust, A/D strafe and Q/E turn (`Steering`, from `PlayerInput::movement` and `turn`). Engines only push ahead and astern. Strafing and
  turning are done by small thrusters on the hull (`MachineKind::Thruster`, `thrusters.rs`), which push away from where they point. How much of
  them still works, of those that push the right way, says how strong each direction is, never 0. Damage makes a ship weaker, but never makes
  it drift another way. `Ship::steering` is what the pilots want now, and shows which thrusters fire (`Steering::fires`).
- Floorplans have thrusters among their mounts. Those without any get four by themselves (`Floorplan::automatic_thrusters`), away from openings.
- `stations.rs` has the other stations. All of its numbers are placeholders:
  - Turrets: a seat (`StationKind::Turret(number)`) controls the machine on the hull with the same number. They shoot `Item::Turret`,
    which nobody carries, over everything on their own hull and never towards it. Each has a `Radar` of its own (`RadarMode::Directed`), narrower than that of the bridge, which
    always looks where the barrel points. What it sees is only on the display next to the seat (`DisplayKind::GunRadar`). Damaged ones shoot slower, destroyed ones not at all.
  - Healing tube: heals what is still attached to whoever stands in it. They can't do anything else, but can leave by interacting.
  - Clone printer: brings dead players back by itself, one after the other. They get a new body and new items, and the old ones stay
    where they died. Using it changes the colour (`Crew::suit`). It costs only time, as there are no resources yet.
  - Lockers: a number key swaps what is in that slot with what the locker has in it.
- Life support is a machine that fills `Ship::air`. Where people can't breathe outside (`BiomeRules::breathable`), it gets out through damaged
  walls and open hatches. Too little only makes people slower, never kills them. There is one number for the whole ship, not for each room.
- Not made yet: the forklift and cargo containers, decorating bedrooms, and hydroponics and the workshop, which Iulia wants to wait with.
- Radar (`radar.rs`): automatic, manual (narrower and further, where the user looks) or off. It works
  unattended. It casts level rays at three heights against the real surfaces, so the environment
  map shows shapes. Fixed things are remembered forever (`echoes`); moving things (`contacts`) are
  replaced each time the beam passes and fade in between. The map shows nothing else.
- Ship information belongs on in-world floor displays (`Display` in the sim, contents in
  `displays.rs` of `render`), not in the HUD. They are hidden when out of sight and crew can stand on them.
- Small displays can hang on walls (`Panel`, drawn by `Hanging` in `displays.rs`), and break with their segment. A right click opens a
  copy in the HUD right above it (`show_panel`), and an arrow shows which can be opened (`draw_arrow`). It stays open only while the player sees the real one, so that the HUD doesn't replace it. For now that is
  only the air level. Contents are made as if the display was lying on the floor, so any `DisplayKind` could hang there.
  Try it with `mouse:display rclick` in a script.
- `Column`s and `Obstacle`s (boxes) are loaded from the biome: the ship collides with them, which damages the walls and machines close to where
  it hit. The ship map shows that. Ships collide as the convex shapes of `Plan::shell`. The towers from `megastructure.rs` are scenery below the ship.
- The platform beside the ship (`Layout::landing`, `Biome::landing`), with its maze, is a placeholder. Surfaces are solid for ships and
  debris, and the lowest rays of the radar see them.
- `Debris` (`debris.rs`) drifts around the first ship. Its shape is made in the sim (`Debris::parts`),
  so the renderer and the radar agree on it.
- Outside gameplay objects move and collide on the flight plane only, as circles, but should look 3D:
  give them height and let them turn in any direction.

### Screens and cameras
- A `Screen` is a row of wall segments (`BlockKind::Screen`, made with `Gap::Monitor`) that looks like a window to the outside, although it
  is inside the ship. Each has its own camera on the hull: a machine, `MachineKind::Camera(number)`. Only one side shows the picture.
- To whoever is in front of it, it is as if there was nothing in between: the rest of the ship behind it isn't drawn, and the outside is
  there instead, at its real size, but as it is around the camera. For the sim it is a wall, which nobody sees or shoots through.
- `feeds.rs` finds the screens in sight (at most `MAX_FEEDS`). For each, the renderer draws the scene once more into the same picture,
  with everything moved so that the camera is where the screen is (`through_camera`). `feed_at` in `common.wgsl` decides for each
  pixel which of them it belongs to, so they never overlap. Alpha in the `about` texture tells `post.wgsl` which one it was.
- Scanlines, fringe and static are in `through_screen` in `post.wgsl`. They get worse with damage to the camera and to the screen. Without the
  camera there is an error message (`add_error`), and a segment of the screen that is broken is a damaged wall like others.
- The bridge has no windows, only screens. The radar, the maps and a second helm are at the bow. Damage cameras with `camera:1` in a script, or in the
  settings in debug mode. The debug setting itself sees everything, so it looks past the screens.

### Vision
- `render/src/vision.rs` casts rays from the player into a 1D map (angle -> distance), and
  `scene.wgsl` tests each pixel against it.
- From a deck above, the outside is seen where the camera's line of sight crosses the player's deck, so that it lines up with the
  windows (`outside_visibility`). People and effects on other levels are
  decided by `sighting.rs` (see Lines), and `thing_visibility` only for those on the same one.
- Each instance has a `Layer` saying what happens when it is out of sight: the ship goes dim,
  creatures disappear, and the outside depends on the `Unseen` setting: a flat colour, or dimmed like
  the ship, with moving things (`Layer::Drifting`) hidden. The colours belong to the biome (`biomes.rs`
  in `render`).
- On ships players see in every direction, so that they can follow what the rest of the crew is doing, but not
  through walls. The outside is dimmed where they can't see. The older versions are still settings
  (`--vision around`, `--vision cone`, `--unseen flat`). Elsewhere they only see in a cone, which narrows while stepping off (`--vision outside`, the default).
- Whoever isn't on a ship sees it closed, with a roof (`Scene::add_hull`), and only the parts that anyone could see from outside. It fades over
  `ROOF_TIME`. For those outside it is `Layer::Hull`, which has a hole around players who are behind it (`hides_player`), and for those on
  another ship it is like the rest of the outside. The debug setting still shows the inside.
- Decks above the player are not drawn; they dissolve as you go down the stairs. Decks below are
  drawn dimmed and creatures on them are hidden.
- Hiding is only visual for now. A real server should avoid sending clients things they can't see.

- The debug setting (`--debug`, or the checkbox) shows everything. Walking through walls is
  `PlayerInput::noclip`, which a real server should ignore.
- "Invisible to enemies" in the debug settings, or `--debug --invisible`, is `PlayerInput::unnoticed`: nobody hostile sees or hears that player,
  not even when they shoot. Use it to watch what NPCs do.

### Rendering
- Shaders: `common.wgsl` is added to the start of `scene.wgsl` and `dust.wgsl`, and `materials.wgsl`
  and `walls.wgsl` go in between for the scene.
- Passes: distance to the outside (small), dust (small), then the scene, which lays the dust over
  outside surfaces only, then the style (`post.wgsl`), then the HUD, which has no effects. Dust is raymarched through noise made at startup (`noise.rs`), and
  stays below the flight plane so that it never hides gameplay objects. It is only visual.
- `look.rs` has the `Style`s (`--style ink`), which are presets for the numbers of a `Look`. `Standard` is what Iulia chose for the
  game: only what is out of sight is dithered. Keep all effects in the shader settings, also those it has switched off. The tint is off
  until the biomes are finished; each has its own (`BiomeLook::tint`, placeholders for now). Try others with
  `--effect grain=0.5` or in the shader settings, where each can be switched off (`Look::off`; draw only with `Look::shown`). For large pixels the scene is drawn with fewer (`Look::block`), so in scene shaders
  `globals.output` is the size of the scene and not of the screen. Besides its colour, the scene writes `about`: how visible each
  pixel is, which way it faces and how far away it is, which dithering and outlines use. Strong colours are dithered and tinted
  less, so people, displays and warnings stay clear. Patterns move along with the floor.
- The scene can have fewer pixels than the screen (`Look::grid`): large pixels are always whole, and the render scale setting
  (`--scale 50`) is scaled up smoothly in `post.wgsl`, for slow computers. What is on displays (`Scene::screens`) must stay
  readable, so then it is drawn apart, as sharp as the screen, and `post.wgsl` puts it on wherever `Layer::Screen` is not covered.
  Look at both when changing effects.
- `Game::danger` goes from 0 to 1 when the player leaves a ship, over `DANGER_TIME`. Effects are weaker where it is safe
  (`Look::aboard`), and there is no fringe or contrast at all. Only ships are safe for now; other safe places belong in `danger` in `game.rs`.
- `Material` (`floorplan.rs` in the sim, numbers matched in `materials.wgsl`) is what an instance is made of. Each is a
  function that takes a `Spot` or parts of it and returns a `Surface`: colour, normal, reflection and glow. They are only
  visual. Look at them by painting walls and floors in the floorplan editor, which offers all of `Material::ALL`.
- `fs_scene` only has the worn metal. Walls and floors of other materials are apart (`Scene::material_walls`) and use `fs_material`, which has
  all of them. In Chrome each
  material in a shader makes every pixel slower, even where it isn't used: with all of them in `fs_scene`, a frame took 29 ms instead of 5. So
  ships only pay for it where they use other materials. Firefox was fine, so measure it in Chrome.
- MSAA is off for WebGPU in browsers on Windows with AMD (`msaa.rs`), because drivers before Adrenalin 26.12.1 can hang the whole computer
  with it (AMD's article PA-375). Without it the scene is drawn straight into the flat textures (`Smooth`).
- TODO: when there is a panel for graphics settings, add MSAA to it. It must be off by default in that case, as `msaa::samples` decides now,
  and on everywhere else. Changing it means making the pipelines and `Targets` again.
- TODO: the game will use a lot of materials, so find a better solution for Chrome. Iulia wants to solve this later.
- `walls.wgsl` has the materials from Iulia's board of inspiration.
  Many are laid out on `Spot::at` (metres sideways and up). Peeling layers use `coat`.
- The ship is worn metal. The detail of materials comes from 3D noise, so it fits any shape. Only the plates need a position along the
  surface: curved meshes provide it (`Vertex::arc`), and the shader works it out for flat ones.
- Colours are written as they look on screen. `Layer::Glow` and `Layer::OutsideGlow` are not lit.
- Lights: at most `MAX_LIGHTS` ceiling lights (`Deck::lights`; only their light is drawn, like
  the ceiling they are invisible), whose shadows come from the same kind of
  map as the player's sight, and the closest `MAX_LIGHTS` lamps on the megastructure. The outside is
  meant to be dark apart from those lamps; the background light is a setting.

- `World::biome` picks the scenery (`--biome`, or the settings). The ship and debris are the same in
  all of them, but obstacles (`Biome::columns`, `Biome::wall`) belong to the biome. How they look is in `biomes.rs` of `render`.
  New `Scenery` needs a number in `common.wgsl`.
  - Concrete: the ground detail, ceiling and shadows are all worked out in the shaders: `sunshine` in
    `common.wgsl` follows a point towards the sun and asks if the ceiling or the ship is in the way. The ceiling itself is never drawn.
  - Space: outside the megastructure, beside one of its walls. The wall is solid (`Biome::wall`) for the
    ship, debris and radar. `space_sunshine` works out the shadow of the ship. The wall is
    cut off below the ship when it would be between the camera and the ship.

### Sectors
- The plan: the world is an endless row of sectors, one loaded at a time, and the ship flies on to the next through an exit. There is no
  way back. So far there is the route (`sector.rs`) and what is in each sector (`sector_plan.rs`), but no way to
  get from one to the next. `World::change_biome` shows them, always as if they were the first of a run, and puts all ships at the entrance.
- A `SectorNode` is a seed, a biome and a depth, and everything else follows from it. `SectorNode::exits` says where its exits lead,
  before anything in the sector is made. Whatever makes a sector must find room for all of them first.
- Each biome has a file in `sim/src/biomes`, called like the biome, with its `BiomeRules`: name, title, description and flavour text, size, edges, debris, whether people can breathe, how many exits and where they can lead, and
  `fill`, which puts things into its sectors. To add one, follow the top of `biomes/mod.rs`, and give it a look in `biomes.rs` of `render`.
  The tests check that nobody gets stuck.
- `fill` adds things with the methods of `Sketch` (`tools.rs`), which refuse whatever would block the way to an exit. `fill_solid` doesn't: whoever made the map has to. Add new kinds of
  things there, with the same check, and not in the files of biomes.
- Use `Rng::of(seed, purpose)` with a new number for each purpose, so that changing one thing doesn't change others, like the route.
- `SectorNode::plan` plans a sector without changing the world: first the exits, in slots along the edge, and then the rest. Ships start at
  the origin facing +Y, and `ROUTE` metres to each side of the straight line to every exit stay empty. Exits aren't in the world yet.
- `Edge` says what keeps ships in: thin walls, solid matter further than anyone can see, or `Biome::pull` brings them back.
- `Obstacle`s are solid boxes that cross the flight plane. Nobody can stand on them.
- `cargo run -p sim --example mapgen -- --seeds 1-16` draws maps from above into `target/mapgen.png`, without the game, and lists those
  where ships can't get through. `--stages` shows each step, `--at dock --span 80` looks closer (or `opening`, `room`, `special`), and `--help` has the rest. Look at many seeds when changing how maps are made.
- `Passages` (`biomes/passages.rs`) makes Maintenance Access. It decides where the void is, on a map of squares (`Cells`).
  `Sketch::fill_solid` turns everything else into `Obstacle`s that touch each other. Ships fit through
  everywhere (`Cells::ways_for_ship`), but only have to be able to turn around at junctions, docks, exits and dead ends. `streets.rs` adds
  streets close to the void, in districts with their own angles, at multiples of how wide people are (`PERSON`). They are lines with a width, as
  they are much narrower than squares. Every street can be reached from an opening to the void. Still missing: ruins.
  What is between streets are blocks that nobody can enter, and will be indestructible.
- `sections.rs` divides streets into sections, about one for each district. They are sealed: people only get from one to another through heavy doors, in 1 to 3
  streets (`Streets::crossings`), and all others that crossed are taken away. Where no door fits, two sections become one, and so do those whose streets lie over each other (`Map::touching`). Openings to the void are only where a heavy door fits
  (`Streets::at_void`), apart from a few docks. Look at them with `mapgen -- --stage 8`.
- `docks.rs` turns some openings into a `Dock`: a platform where a ship fits with its hatch, and can turn around. Every street can be reached from one. None are at the entrance or
  at exits (`Dock::is_at`).
  Its numbers for the hatch are those of the ship (`Deck::lower`), so change both together.
- `rooms.rs` adds a `Room` beside some streets. `Room::from_dock` is how far people walk to it: far ones are more common and have more in them. A few are
  `special`, for things that aren't found everywhere. `Room::resources` are only places in corners; what is there is decided later.
- `furniture.rs` puts shelves, cabinets and bulky machines into rooms (`Room::furniture`, then `Burrow::furniture`). They are solid: people walk around them, and
  bullets hit them up to `FurnitureKind::height`, but nobody is hidden behind them. Doors, the middle of rooms and `Room::resources` stay free, and people get everywhere.
  Later there will be items on and around them. What they look like is in `street_furniture.rs` of `render`. The parts that are `Detail::Off` are always drawn, as everyone
  has to see what is solid, and the others are decorations. A new kind needs a height, a size, a place in `PURPOSES` and a model. Look at them with
  `cargo run -- --biome maintenance_access --seed 2 --network 1 --pos -45.78,-103.01`.
- `networks.rs` makes what people walk on from the same map: a `Network` is all streets, rooms and docks that people can walk to from each
  other, and gets one surface (`Passages::floors`). The one closest to the entrance comes first. Start in any of them with
  `cargo run -- --biome maintenance_access --network 2`; `--outside` is number 0.
- The edge of the void is shared between networks (`share_cliffs`), with holes for the docks and streets of all of them, because sight and bullets
  are stopped by the walls of every network. Where a floor ends beside something solid there must be a wall, also close to openings (`Burrow::shut`).
  The tests in `sim/tests/streets.rs` look for gaps.
- Streets can have doors (`Burrow::doors`), at any angle. Each is an entity with a `Door`, like hatches, whose `DoorKind` says how it opens, and a
  gate in the navmesh. People can't walk through until it is nearly open, but see and shoot through the gap as soon as there is one (`Door::solid`).
  The posts beside them (`Burrow::posts`) are solid too, and belong to the walls.
  There are three styles (`DoorStyle` in `sim/src/doors.rs`, looks in `passages.rs` of `render`): light ones slide to one side, split ones to both, and
  heavy ones turn and then swing. What swings is solid all the time (`Door::leaf`), and waits for people who are in its way (`World::swings_into_someone`).
  Their lights turn green as soon as someone opens them, and amber when someone shuts them. Red is for locked or broken ones, which don't exist yet.
  They stay the way people leave them. `World::in_reach` ignores those behind walls.
  `biomes/doors.rs` decides where they are: heavy ones between sections and wherever streets reach the void, light ones at most rooms, split ones at special
  rooms and at about two thirds of the side streets where they leave a main street. Streets with rooms have some more at their other ends: split ones, or light ones in
  narrow streets. How likely each is, is at its start. Try them with
  `cargo run -- --biome maintenance_access --seed 2` and `--network 0 --pos -1.02,1.03` for a heavy one, `--network 0 --pos -17.72,76.25`
  for one to another section, `--network 0 --pos -5.06,5.12` for a split one, and `--network 0 --pos -22.17,41.98` for a light one.
- `street_surfaces.rs` in `render` gives each section a look of its own (`Look`), which changes exactly at heavy doors, so people notice where they are. It finds the sections
  by what floors touch, and remembers all walls and floors. How they look is in `streets.wgsl`, in a shader of its own (`fs_street`) with a few cheap patterns, as all
  materials together are too slow in Chrome: there these take 0.2 ms at most. Keep it that way, and never use red, amber or green. Floors lie over each other where streets meet, so
  a section has one direction for all of its streets, or they would flicker. Rooms have their own, and are a millimetre higher.
  All of them are metal, like inside a ship. Tiles and concrete are for later biomes.
- Parts of street doors are made of a `Finish` (`passages.rs` of `render`), which `door_surface` in `streets.wgsl` draws in the space of each part, so patterns move and
  turn along with it. Keep paint dull enough that it isn't washed out right below a lamp.
- The client only draws networks closer than `NEAR`. The shadows of ceiling lights are worked out when they are first needed (`LightMaps`).
- Such a surface has a `Burrow` (`burrow.rs`) in its `Layout`: only a list of floors, dug into something solid. Its walls are wherever floors
  end (`Tunnels`). They aren't segments, so nothing breaks them, and `World::blocks` doesn't know them: ask `Space` (see Lines).
  There can be very many, so both walls and large navmeshes are looked up with a `Grid` (`grid.rs`).
  People walk there as circles that slide along the walls (`Grounds`), so there is nothing invisible in the way. They get closer to walls than
  on ships (`CLOSEST`), as streets are narrow. The polygons of the navmesh are only for finding the way.
  Ships bump into its platforms and the `Obstacle`s around it, but not into the area around all of it.
- `Obstacle`s of this biome are drawn lower than they are (`TOP` in `passages.rs` of `render`), to look into streets from above. They cover all
  streets, and are only left out where someone at that height has one in sight (`is_opened` in `scene.wgsl`), so nobody sees around corners. Walls that hide what someone sees are left out too (`Layer::StreetWall`).
  Doors aren't: they are drawn whole, also in front of floors, so that both lights show, or not at all (`is_in_sight` in `passages.rs`).
  They fade quickly in between (`DoorsInSight`), and their top fades where it would cover the player's head (`is_over_player`). The shader knows the closest of them as boxes (`Uncovered`), and leaves out what covers the
  streets in front of those (`is_before_door`).
- `street_decor.rs` in `render` makes the decorations of streets, by the same rules as on ships, and `Decorator` shows both. They are made
  once for each network, and only those close to the player are sent, whenever they get to another square of `PART` metres. What hangs on walls is
  `Layer::StreetDetail`, which is seen wherever the wall behind it is. Vents stay away from doors, corners and other walls (`is_free`).
- `street_pipes.rs` lays pipes, ducts and cables. They come from the docks and go to every room by the shortest way (`flows`), so streets have more and
  thicker ones the more rooms they lead to, and following thick ones leads to a dock. Pipes are on the left of who walks away from a dock, and cables on
  the right. Each kind (`Lane`) has its own height, so they never cross. Across side streets they go below a grate (`Plumber::cross`). Nothing is where
  heavy doors swing to. Keep their colours dull: only the lights of doors are red, amber or green.
  People can rely on cables (`CABLES`): they are on the way to every room, and never in streets that lead to none. They get fewer with each room that
  branches off: two trays, then one, then three cables, then one (`cables`), and end in a box at the entrance (`Plumber::feed_rooms`). So add nothing that looks
  like them elsewhere. Trays below the ceiling also only hang on those ways. The test `whoever_follows_cables_finds_every_room` measures the gaps.
  Some pieces have the colour of their area instead (`accent`), as landmarks. Large grilles, which are higher than walls are drawn, come first, and
  pipes end beside them (`Plumber::grilles`). What is higher than the cover is only drawn where the wall is in sight (`sticks_out` in `scene.wgsl`).
  Fans are turned by the shader (`spinning`), so nothing is sent for them.
- `street_props.rs` puts hatches, fans, cabinets and so on onto walls, below the pipes, and tells `Pipes` what it takes (`take`), before the vents.
- `street_decals.rs` puts rust below joints of pipes (`Pipes::joints`), stains below vents and fans, cracks at corners, and numbers onto walls.
  On floors there are puddles below joints that drip and at drains, and stains around hatches and ports. Each is a very thin plate, whose pattern is
  worked out in `decal` and `spill` in `scene.wgsl` by its kind in `torn.w`. `opacity` is how faint it is. Everything has a cause, so add new ones where something
  is that explains them. Rooms have an R and their number at the entrance, and streets the letter of their area. None of it is known to the sim yet.
- `street_lamps.rs` has the lamps of streets: tubes with a grille below the ceiling, one lamp exactly where each of `Deck::lights` is, except at docks, which have no ceiling.
  They belong to what hangs there (`street_hanging.rs`), which goes around them, but only fade right in front of the player. Each section has a tint (`TINTS`), from cold to warm, different from behind its doors. About one in seven flickers: `power` in there and `lamp_power` in
  `scene.wgsl` must match, and never flash more than three times in a second. Drops fall from some joints into their puddles (`Drip`), moved by the shader. All of it follows from
  the clock, so nothing is sent. What a `Layer::StreetDetail` does by itself is in `torn.z`: below 100 it spins, from 100 it drips. For `Layer::StreetHanging`, 200 and more is a tube, and 300 the rest of a lamp. No steam in this biome.
- `ambience.rs` in the client plays what is always to be heard there: lamps hum, bad ones buzz, drops land. These aren't `Noise`s, so enemies don't hear them and nothing is drawn.
- `street_floors.rs` puts flat things into floors. `street_hanging.rs` has what hangs from the ceiling, which is higher than the walls are drawn. That is
  `Layer::StreetHanging`, with a pipeline that doesn't write depth, drawn after floors and walls but before people, so it never covers anybody. It
  fades around the player (`is_hanging_left_out` in `scene.wgsl`).
- `void_lights.rs` in `render` lights the void: a few big panels along its edge (`big_lamps`), dark in between, and where streets reach it a small lamp
  and markers, which are blue along the platforms of docks and white beside other openings (`Place`). Some are missing, dead or flicker (`State`). Only
  the closest `MAX_LIGHTS` lamps give light (`Scene::pick_lamps`). Taller walls around the void were tried, and are on the branch `tall-walls`.
- `passages.rs` in `render` draws the doors of streets, and in debug mode where streets, rooms, docks (purple) and exits (red) will be. It makes
  the map again from `World::sector`, and shows more than what is in the world. See a map from `mapgen` in the game with
  `cargo run -- --debug --biome maintenance_access --seed 2`.

### Git
- This repo uses SHA-256 object hashes, because the GitHub repo was created that way.

### Web limits
- The web build has its own profile (`web` in `Cargo.toml`) that makes the download small. The simulation is still
  compiled for speed.
- Must work on the WebGL2 fallback: no compute shaders, no storage buffers.
- The HUD is egui (`hud.rs`). egui decides the wgpu version, so bump `wgpu`, `egui`, `egui-wgpu`
  and `egui-winit` together.
- `renderer.rs` draws into any texture; `gpu.rs` is only the window's surface.
- The script in `index.html` looks for newer builds, by the hashes in the names of the files. An old page refreshes itself when it
  starts, or when a server refuses it for its version (`OTHER_VERSION`), but only once for each build. While someone plays it only
  offers to, because refreshing ends a game played alone.
- `.github/workflows/pages.yml` deploys the web build to GitHub Pages on every push to `main`.
