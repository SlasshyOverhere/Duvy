# Rune patterns: a field guide

Reference checkout: `C:\Users\suman\.local\share\opencode\files\reference\rune`. Snippets are copied from that source; `// ...` marks elided lines. Debug binaries built with `rune::run` / `App::run` include the headless CLI automatically.

## 1. App entry, scenes, windows, chrome

`rune::run(spec)` is `App::new(spec).run()`.

```rust
// examples/hello/src/main.rs
fn main() {
    rune::run(AppSpec::<State> {
        scenes: &[("on", |s| s.on = true)],
        ..AppSpec::new("Hello", (320.0, 200.0), State::default, view)
    });
}
```

`AppSpec<S>` fields (crates/rune/src/tooling.rs): `title`, `size`, `min_size`, `init: fn() -> S`, `view: fn(&S, &mut Cx<S>) -> El`, `scenes`, `fonts`, `families`, `setup: Option<fn(&mut S, Waker)>`, `poll: Option<fn(&mut S, f64, &mut Tx) -> bool>`, `on_key`. Scene fns are `fn(&mut S)`; the CLI picks one with `--scene NAME`. `AppSpec::new(title, size, init, view)` defaults the rest.

```rust
// examples/settings/src/main.rs
let handle = app.handle();
app.init(move || Settings { app_handle: Some(handle), ..Settings::default() }).run();
```

Useful `App` builders: `App::new(spec)`, `.init(|| S)`, `.handle() -> AppHandle<S>`, `.on_ready(|&WindowHandle| ...)`, `.window_options(WindowOptions)`, `.chrome(Chrome)`, `.titlebar(Titlebar)`, `.color_scheme(ColorScheme)`, `.media_keys()`, `.prewarm_effects(bool)`, `.windowless()`, `.run()`.

Custom titlebar:

```rust
// examples/launch-floor/src/main.rs
app.titlebar(rune::Titlebar::new(TITLEBAR_H)).chrome(rune::Chrome {
    full_size_content: true,
    traffic_lights: Some((20.0, 20.0)),
    drag_regions: true,
})
```

```rust
// examples/settings/src/chrome.rs
let leading = insets.leading.max(space::S3);
let trailing = insets.trailing.max(space::S3);
row().key("titlebar").h(40.0).w_full().pl(leading).pr(trailing)
    .center_y().justify_between().window_drag()
```

`ChromeInsets` has `leading`, `trailing`, `height`, `top`. In the view, `cx.chrome_insets()` reads them, `cx.is_maximized()` / `cx.is_full_screen()` read state, and `cx.titlebar_height(pts)` / `cx.set_titlebar(tb)` adjust it. `Tx` drives the window: `tx.toggle_maximized()`, `tx.set_full_screen(bool)`, `tx.minimize()`, `tx.close_window()`, `tx.set_title(...)`. `Titlebar::new(h).controls(false)` hides native controls; `.own_frame(true)` asks for Rune's frame on Linux.

`WindowOptions`: `transparent`, `borderless`, `click_through`, `always_on_top`, `visible`, `position`, `physical_size`, `min_size`, `max_size`, `resizable` (e.g. `WindowOptions { transparent: true, ..Default::default() }`).

Multi-window: `rune::run_windows(|displays| vec![WindowSpec::new("main", spec)])`; `WindowSpec::new(key, AppSpec)`, `.options(WindowOptions)`, `.state(s)`. Secondary windows over shared state: `SharedWindowSpec::new(key, title, size, view)` opened with `tx.open_shared_window(spec)` or `AppHandle::open_shared_window(spec)`.

## 2. State, view, Cx, Tx

State is ordinary Rust owned by the app; the view borrows it.

```rust
fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(cx.system_dark());
    // ...
}
```

Handlers queue mutations; they do not run during layout:

```rust
// examples/todo/src/main.rs
.on_press(move |s: &mut State| {
    if let Some(t) = s.todos.iter_mut().find(|t| t.id == id) { t.done = !t.done }
})
```

```rust
// examples/frosted-bar/src/main.rs
.on_press_tx(move |s: &mut State, tx: &mut Tx| {
    s.tab = i;
    tx.scroll_to("list", 0.0, i as f32 * 520.0);
})
```

After a handler mutates state, Rune re-runs `view`. `tx.instant()` applies the change without animation; `tx.live_only()` makes a high-frequency handler skip the view commit; `tx.motion(spring)` / `tx.motion_curve(anim)` / `tx.color_motion(spring)` choose the transition.

`Cx<S>` (read-only context: environment and window facts, no state): `cx.system_dark()`, `cx.safe_area() -> [f32; 4]` (`[top, right, bottom, left]`), `cx.locale() -> Option<&str>`, `cx.scroll_bars()`, `cx.overlay_scroll_bars()`, `cx.is_reduced_motion()`, `cx.system_text_scale()`, `cx.chrome_insets()`, `cx.is_maximized()`, `cx.is_full_screen()`, `cx.window_backdrop()`, `cx.titlebar_height(pts)`, `cx.set_titlebar(tb)`, `cx.press_cursor(cursor)`, `cx.focus_ring(w, offset, color)`.

`Tx` (write side handed to handlers, `poll`, `on_key`): `tx.instant()`, `tx.animated()`, `tx.live_only()`, `tx.local_only()`, `tx.motion(spring)`, `tx.motion_curve(anim)`, `tx.color_motion(spring)`, `tx.settle()`, `tx.request_poll()`, `tx.wake_after(Duration)`, `tx.wake_at(secs)`, `tx.scroll_to(key, x, y)`, `tx.scroll_to_instant(...)`, `tx.scroll_into_view(key)`, `tx.stop_scroll(key)`, `tx.focus(key, ring)`, `tx.set_title`, `tx.minimize()`, `tx.toggle_maximized()`, `tx.set_full_screen(bool)`, `tx.close_window()`, `tx.quit()`, `tx.set_color_scheme(scheme)`, `tx.set_window_backdrop(b)`, `tx.set_font_families(sans, mono)`, `tx.announce(text, LiveRegion)`, `tx.open_url(url)`.

Caching derived data: `Tracked<T>`, `Derived<T>` and `region("key", || ...)`; e.g. `region("summary", || text(s.joined.get(|| s.names.join(", ")).as_str()))`.

## 3. Background work

Off-thread primitives live in `rune::task` (rune-core):

- `rune::task::spawn(name, || { ... }) -> std::io::Result<()>`: one-off work on a shared pool.
- `rune::task::serve(name, rx, |msg| ControlFlow::Continue(()))`: long-lived service draining a `Receiver<T>`; break with `ControlFlow::Break(())`.
- `rune::task::sleep(Duration)`: thread sleep, or a fiber wait on web.

The work closure is `FnOnce() + Send + 'static`; it cannot touch the UI. Send results back through `AppHandle`:

```rust
// examples/settings/src/main.rs
rune::task::spawn("settings login item", move || {
    let result = rune::set_login_item(target);
    handle.update_if(move |s, _| {
        // ...
        true
    });
})
.ok();
```

`AppHandle::update(f)` always wakes the window; `AppHandle::update_if(f -> bool)` wakes only when `f` says view-visible state changed (it returns whether the frame went stale). `AppHandle` is `Send + Clone`; get it from `App::handle()` before `run`, or store it in state.

For latest-wins queries use `Latest<T>` (`rune::Latest`):

```rust
// examples/fetch/src/lib.rs
state.latest.request(path, move |target| {
    // Drop in any blocking HTTP client here (for example `ureq::get(&target)` or
    // `reqwest::blocking::get(&target)`): `Latest` runs this closure on its worker pool.
    let res = std::fs::read_to_string(&target)
        .map_err(|e| format!("Read {target}: {e}"))
        .and_then(|raw| format_json(&raw));
    (initial, res)
});
```

```rust
// examples/fetch/src/lib.rs
spec.setup = Some(|s: &mut State, waker| s.latest.set_waker(waker));
spec.poll = Some(|s: &mut State, _, tx: &mut Tx| {
    let Some((initial, res)) = s.latest.take() else { return false };
    s.status = Status::from_result(res);
    if initial { tx.instant(); }
    true
});
```

`Latest::request`, `.request_opt`, `.request_if_changed(&key, ...)`, `.debounce(Duration)`, `.take()`, `.is_pending()`, `.cancel()`, `.set_waker(waker)`. The worker never touches state; only `poll` on the UI thread takes the answer. For async HTTP, run your own tokio runtime on a `task::spawn` thread and push results with `handle.update_if`; never block the UI thread on a future.

Polling when there is no waker: call `tx.wake_after(Duration::from_millis(33))` while playing/seeking and return `true` only when visible state changed. `poll` decides whether the window draws another frame, so return `false` at rest.

## 4. Images

`Pixels` is a cheap, cloneable handle to RGBA8 pixels:

```rust
// examples/shapes/src/main.rs
let px = Pixels::new();
px.set(4, 4, rgba);
```

- `Pixels::new()`, `Pixels::from_rgba(w, h, Vec<u8>)`, `Pixels::from_shared(w, h, Arc<[u8]>)`
- `px.set(w, h, rgba)`, `px.set_shared(...)`, `px.replace(w, h, rgba) -> Vec<u8>` (recycles the old buffer), `px.size()`, `px.rgba()`.
- Element builders: `.pixels(&px)` (intrinsic size), `.pixels_fit(&px, SurfaceFit::Fit | SurfaceFit::Fill)`, `.pixels_wrap(&px, placed, PixelsWrap::Repeat)`, `.pixels_tile(&px, [w, h])`, `.pixels_tint(color)`, `.image_filter(ImageFilter::Nearest)`.

`SurfaceFit::Fit` letterboxes; `SurfaceFit::Fill` covers and crops (crates/rune-image/src/place.rs).

Decode files/URLs/bytes off-thread with `ImageCache`, created in `setup` with the app waker:

```rust
// examples/matched/src/main.rs
s.cache = Some(ImageCache::new(waker));
```

- `cache.load(bytes)`, `.load_scaled(bytes, size_pt, scale)`, `.file(path, size_pt, scale)`, `.url(url, size_pt, scale)`, `.svg(bytes, size_pt, scale)`, `.load_mime(bytes, mime, size_pt, scale)`
- `cache.rgba(w, h, bytes)`, `cache.rgba_into(&target_pixels, w, h, bytes)` (mipmapped upload into an existing `Pixels`)

An `Image` has `.pixels()`, `.size()`, `.intrinsic_size()`, `.is_ready()`, `.error()`, `.wait()`, `.is_animated()`. Placeholder while decoding or on failure:

```rust
// examples/video-player/src/main.rs
if thumb.is_ready() {
    tile.pixels_fit(thumb.pixels(), SurfaceFit::Fill)
} else {
    tile.fill(t.control_track)
}
```

## 5. Inputs, scrolling, virtual rows, overlays, toasts

Text input: `text_input(&TextEdit, TextStyle)`; `TextEdit::new("data.json")` starts the model, and `edit.text` is the current string.

```rust
// examples/fetch/src/lib.rs
let field = text_input(&state.target, type_::BODY).key("target").label("JSON URL or path")
    .placeholder("JSON URL or path", t.text_secondary).color(t.text)
    .grow(1.0).h(44.0).padding(12.0).radius(10.0).fill(t.card)
    .on_edit(|s: &mut State| &mut s.target)
    .on_submit(|s: &mut State, _| fetch_target(s, false));
```

Also `.single_line()`, `.secure()`, `.max_len(n)`, `.on_input_change(|s, tx| ...)`, `.on_input_selection(...)`, `.animate_edit_layout()`, `.return_inserts_newline(true)`.

Scrolling: put `.scroll(ScrollSpec { stick_bottom: false })` on a bounded container (`ScrollSpec::stick_bottom()` for transcripts). `.scroll_x()` / `.scroll_xy()` for other axes.

```rust
// examples/kit-gallery/src/stories/index.rs
col().key("index-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false })
    .child(rows)
```

A grown scroll view inside an unbounded column collapses to 0 pt: bound an ancestor with `.h(..)` / `.h_full()` and add `.min_h(0.0)` on every intermediate flex column (crates/rune/README.md). Also `.sticky_top(inset)`, `.sticky_bottom(inset)`, `.scroll_edge_fade(width)`, `.on_scroll_offset(|ScrollPos| ...)`, `.scroll_anchor()`.

Virtual rows mount only what is visible plus overscan:

```rust
// examples/kit-gallery/src/stories/index.rs
col().key("index").w_full().padding(24.0).gap(24.0).growth(GrowthSpec::default())
    .virtual_rows(
        STORIES.len(),
        120.0,
        |_: &G, i| Cow::Borrowed(STORIES[i].0),
        move |s: &G, i| {
            // ...
            col().w_full().gap(8.0).child(f(s, k, &mut discard))
        },
    )
```

`El::virtual_rows(count, estimated_row_height, key_fn, build_fn)`, plus `.virtual_rows_version(version)`, `.virtual_rows_append_only()`, `.virtual_overscan(..)`, `.on_visible_rows(..)`.

Overlays: any element positioned `.absolute(left, top)` / `.pin(l, t, r, b)` can be anchored to another key with `.anchored("anchor-key", Side::Right, Align::Start, 6.0)`, `.anchored_fit(...)` (clamped and scrollable), `.anchored_in("boundary-key")`, `.anchored_backdrop("key")`. A modal dialog uses `.modal(click_outside, |s| dismiss)` (or `.modal_trap()`), and `.on_escape(|s| ...)` handles Escape. `Tx::popup_menu(PopupMenu, anchor, on_pick)` opens a native menu; `PopupMenu::new().item(PopupItem::new("id", "Title")).separator()`.

rune-kit has ready-made overlays; they mount into a `Vec<El>` layer rendered above the body:

```rust
// examples/kit-gallery/src/stories.rs
Dialog::new("dialog", "Dialog").description("Description").open(is_open(s, "dialog"))
    .on_close(close).child(body_text(k, "Dialog body content.")).build(k, layer);
```

```rust
// examples/kit-gallery/src/stories/overlays.rs
Menu::new("menu-checkbox")
    .trigger(menu_button(k, "View", "menu-checkbox", open))
    .item(MenuItem::new("Word wrap").shortcut("⌥ Z").checked(!s.is("wrap")).on_select(flip("wrap")))
    .open(open).on_close(close).build(k, layer)
```

Mount with `rune_kit::root(body, layer)` (settings does `rune_kit::root(window, overlays)`). Build popovers with `Popover::new(key).trigger(el).title(..).open(..).on_close(..).build(k, layer)`. `Dialog` supports `.width(f)`, `.fit()`, `.footer(el)`, `.close_label("..")`, `.close_disabled(bool)`; `Popover` and `Menu` return their trigger element.

Toasts:

```rust
// examples/kit-gallery/src/stories/overlays.rs
let t = Toast::new("download", "Download started...").description("23% · 2 min left").closable()
    .action(k, "Cancel", false, |s: &mut G, _: &mut Tx| s.open = None)
    .build(k);
layer.push(ToastRegion::new().toast(t).build(k));
```

`Toast` also has `.icon(k, &ICON)` and `.action(k, label, primary, on_press)`; `ToastRegion::new().toast(el)` stacks them. Built-in tooltips: `.help("text")`, `.help_keys(["⌘", "K"])`, `.help_side(Side::Top)`, `.help_open(bool)`.

## 6. Video

`Player` is a cheap cloneable handle; `El::video(&player, SurfaceFit::Fit)` draws it.

Constructors: `Player::new(MediaSource)`, `Player::file(path)`, `Player::url(url)`, `Player::audio(source)` (unmuted, no element), `Player::request(url).header(name, value).video()` / `.audio()`. `MediaSource` is `File(PathBuf)` or `Url(String)`; `From<&str>` picks by `://`.

Controls: `.play()`, `.pause()`, `.seek(seconds)`, `.seek_fast(seconds)` (keyframe while dragging), `.step(frames)` (pauses and steps, plus or minus), `.set_rate(f32)`, `.set_looping(bool)`, `.set_muted(bool)`, `.set_volume(f32)`, `.set_output_device(Option<&str>)`, `.set_waker(Waker)`, `.preload()`.

Reads: `.state() -> PlayerState` (`Loading`, `Ready`, `Playing`, `Ended`, `Failed(String)`), `.is_playing()`, `.is_seeking()`, `.time()`, `.presented_time()`, `.duration()`, `.frame_duration()`, `.natural_size()`, `.has_sound()`, `.looping()`, `.rate()`, `.output_device()`.

```rust
// examples/video-player/src/main.rs
let (w, h) = s.clip.natural_size().unwrap_or((16, 9));
let frame = el().key("video").w(WIDTH).h(WIDTH * h as f32 / w as f32).radius(10.0).on_press(toggle);
let media = if s.hidden { frame } else { frame.video(&s.clip, SurfaceFit::Fit) };
```

Structure of the example: `Viewer { source, clip, waker, filmstrip, scrub_target, last_time, ... }`. `setup` stores the waker and calls `clip.set_waker(waker)`; `poll` wakes about 30 Hz while playing/seeking and reports changed state; `view` draws the video, a scrub bar (`El::on_drag` with `Phase::Down/Move/Up` calling `seek_fast` then `seek`), the filmstrip and a status label; `on_key` maps Space/arrows/media keys to player calls. Media keys reach `on_key` only after `App::media_keys()`.

Thumbnails (background filmstrip):

```rust
// examples/video-player/src/main.rs
let mut req = Thumbnails::request(s.source.clone()).times(times).max_size(160)
    .precision(ThumbnailPrecision::NearestKeyframe);
if let Some(waker) = s.waker.clone() { req = req.waker(waker); }
s.filmstrip = Some(req.start());
```

`Thumbnails::request(source).times(..).at(t).max_size(px).precision(..).waker(w).start()`; read with `.frames()`, `.frame(i)`, `.len()`, `.completed()`, `.is_done()`, `.wait()`, `.cancel()`. A `Thumbnail` has `.pixels()`, `.is_ready()`, `.error()`, `.requested_time()`, `.actual_time()`.

Subtitles: `clip.add_text_track(url, language, label) -> Option<u64>`, `.replace_text_track(id, ..)`, `.remove_text_track(id)`, `.clear_text_tracks()`, `.select_text_track(Some(id) | None)`, `.active_text_track()`, `.active_text_cues() -> Vec<String>`, `.active_text_cue() -> Option<String>`. WebVTT tracks are only implemented on web (`wasm32` + `web-video`); elsewhere these return `None` / `false` / empty. Draw the cues yourself as Rune text over the video.

## 7. Headless verification

Debug builds of any `rune::run` / `App::run` binary accept:

```sh
S=target/debug/settings
$S --list-scenes
$S --snap out.png [--scene light] [--at 0.4] [--settle] [--size 620x520] [--scale 2]
$S --tree tree.json [--settle]
```

`--snap` writes the first frame (or the frame at `--at` seconds) as PNG; `--scene` applies one of `AppSpec::scenes`; `--settle` runs zero-dt settle passes before capture; `--tree` writes elements, layout/drawn rects, styles and the a11y tree as JSON. Also `--window KEY --list-windows`, `--script file.json --frames N --every K --strip strip.png`, `--video out.mp4`, `--trace run.jsonl`. Release builds need the `tooling` feature. Headless runs use the real renderer and layout on a deterministic virtual clock and need no display server.

Prefer Runtime tests in `cargo test` for interaction and layout assertions:

```rust
// examples/hello/src/main.rs
let env = Env { system_dark: true, scale: 2.0 };
let mut rt = Runtime::new(State::default(), view, (320.0, 200.0), env);
rt.frame(0.0);
let knob_x = |rt: &Runtime<State>| rt.presented("knob").unwrap().0[0];
let off = knob_x(&rt);

let (x, y) = rt.find("switch").unwrap();
rt.pointer_down(x, y);
rt.pointer_up(x, y);
for _ in 0..6 { rt.frame(1.0 / 60.0); }
assert!(rt.state.on);
```

`Runtime::new(state, view, viewport, Env)`; `Env::new(dark, scale)` or `Env { system_dark, scale }`. Drive it with `rt.frame(dt) -> bool` (does more work remain?), `rt.find(key)`, `rt.click(key)` / `rt.try_click(key)`, `rt.pointer_down/up/move`, `rt.key(KeyEvent { key, mods })`, `rt.touch`, `rt.fling`, `rt.update(|s, tx| ...)`, `rt.presented(key) -> Option<([f32; 4], f32)>`, `rt.accessibility_tree()`, `rt.accessibility_action(key, accesskit::Action::Click, None)`. Public test-only knobs: `rt.poll = Some(poll)`, `rt.on_key = Some(on_key)`, `rt.media_keys()`, `rt.set_media_keys(bool)`, `rt.set_maximized(bool)`, `rt.set_full_screen(bool)`, `rt.set_window_backdrop(b)`.

For a whole `App` (fonts, poll, on_key, handle queue, close/quit hooks): `app.headless_runtime((w, h), Env::default())` or `app.headless_runtime_with_on_ready(...)`; `on_ready` is skipped by default. `Runtime::update` / `update_if` and `Runtime::frame` drain `AppHandle` updates at the start of a frame.

## 8. Layout and style cheat sheet

Every element defaults to `display: flex`, `position: relative`, `flex-shrink: 0`, `box-sizing: border-box`; `col()` is a column flexbox, `row()` / `el()` / `text()` are rows. Borders paint inside the box with zero layout width unless `.border_layout()`.

| Area | Methods |
| --- | --- |
| Constructors | `row()`, `col()`, `el()`, `text(impl Into<String>)`, `spacer()`, `hairline(color)`, `rule(width, color)`, `rich(content, spans)`, `icon(&Icon, size)`, `canvas(Shape)`, `grid(cols, cell_w, cell_h, rows)`, `text_input(&TextEdit, TextStyle)` |
| Size | `.w(f)`, `.h(f)`, `.size(w, h)`, `.w_full()`, `.h_full()`, `.w_frac(f)`, `.h_frac(f)`, `.w_fit()`, `.h_fit()`, `.min_w(f)`, `.min_h(f)`, `.max_w(f)`, `.max_h(f)`, `.aspect_ratio(r)` |
| Flex | `.grow(g)`, `.shrink()`, `.shrink_by(f)`, `.center()`, `.center_y()`, `.items_start()`, `.items_center()`, `.items_end()`, `.items_stretch()`, `.justify_start()`, `.justify_center()`, `.justify_between()`, `.justify_end()`, `.justify_around()`, `.justify_evenly()`, `.self_start()`, `.self_center()`, `.self_end()`, `.self_stretch()`, `.flex_wrap()` |
| Spacing | `.padding(p)`, `.px(p)`, `.py(p)`, `.pt/.pb/.pl/.pr(p)`, `.mx/.my/.mt/.mb/.ml/.mr(m)`, `.gap(g)`, `.gaps(row, column)` |
| Position | `.absolute(left, top)`, `.pin(l, t, r, b)` (each `Option<f32>`), `.sticky_top(inset)`, `.sticky_bottom(inset)`, `.grid_columns(&[GridTrack])`, `.grid_place(col, cols, row, rows)`, `.equal_columns(n)`, `.auto_fit_columns(min_w)` |
| Paint | `.fill(color)`, `.radius(r)`, `.corners([f32; 4])`, `.continuous_corners()`, `.border(w, color)`, `.border_sides([w; 4], color)`, `.border_gradient(w, top, bottom)`, `.border_dash(dash, gap)`, `.shadow(y, blur, color)`, `.box_shadow(Shadow)`, `.gradient(top, bottom)`, `.linear_gradient(angle, stops)`, `.radial_gradient(..)`, `.conic_gradient(..)`, `.opacity(o)`, `.blur(sigma)`, `.brightness(f)`, `.dim(alpha)`, `.outline(w, offset, color)`, `.clip_soft(fade)`, `.clip_rounded(r)`, `.clip_corners([f32; 4])`, `.clip_fade(l, t, r, b)` |
| Text | `.font(TextStyle)`, `.color(c)`, `.align(Align)`, `.align_y(Align)`, `.wrap()`, `.truncate()`, `.truncate_middle()`, `.truncate_fade()`, `.text_case(TextCase)`, `.text_stroke(w, color)`, `.text_shadow(dx, dy, blur, color)`, `.text_gradient(Gradient)`, `.line_height_mode(mode)`, `.justify()`, `.hanging_indent(pts)` |
| Interaction | `.on_press(f)`, `.on_press_tx(f)`, `.on_drag(f)`, `.on_hover_change(f)`, `.on_scroll_offset(f)`, `.on_double_press(f)`, `.on_secondary_press(f)`, `.hover(color)`, `.press(color)`, `.hover_fill(color)`, `.press_fill(color)`, `.hover_border(color)`, `.press_border(color)`, `.press_scale(f)`, `.focusable(true)`, `.press_on_return()`, `.key_layer(f)`, `.on_key(f)`, `.on_key_preview(f)`, `.on_escape(f)`, `.window_drag()`, `.hit()` |
| Semantics | `.key("...")`, `.role("button")`, `.label("...")`, `.checked(bool)`, `.a11y_hidden()`, `.help("...")`, `.range_value(v, min, max)`, `.range_step(step)`, `.a11y_value(text)` |
| Children | `.child(el)`, `.children(iter)` |

Design tokens (`rune::tok`):

```rust
let t = tok::theme(dark);   // Theme: bg, card, card_border, text, text_secondary, separator,
                           // control_track, control_off, indicator, knob, hover, press,
                           // shadow, shadow_soft, edge, knob_shadow
tok::accent(0, dark)       // 6 accents: blue, purple, pink, orange, green, graphite
type_::TITLE              // 13/600; BODY 13/400; LABEL 12/500; SECTION 11.5/600; MONO_CAPTION 12/500
type_::BODY.mono()        // TextStyle::{new, italic, mono, family, lh, tracking, features,
                          //              variations, optical_size}
TextStyle::new(11.0, 650.0).features("'tnum' 1")
radius::SM                // 6.0; MD 8.0; LG 12.0
space::S1                 // 4.0; S2 8.0; S3 12.0; S6 24.0
motion::SNAPPY            // motion::CALM and the rest of rune_motion::motion
oklch(0.62, 0.16, hue)     // oklcha(l, c, h, alpha); Color::WHITE.alpha(0.6)
```
