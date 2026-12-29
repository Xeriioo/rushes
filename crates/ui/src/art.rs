//! Images on screen: asked for by name and size, decoded in the background, freed when the budget is reached.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use artwork::{Pixels, Shelf};
use gpui::{
    App, AsyncApp, Bounds, Corners, Global, IntoElement, Pixels as Px, RenderImage, Styled, Task, Window, canvas, fill,
    point, px, size,
};
use library::Art;

use crate::theme::Theme;

/// Reads the bytes of an image, on a background thread.
pub type Fetch = Arc<dyn Fn(&Art) -> Result<Vec<u8>, artwork::Error> + Send + Sync>;

/// Memory for decoded images. A full wall at 1440 × 900 needs about 12 MB, a picture 4 MB.
const BUDGET: usize = 96 << 20;
/// Images decoded at the same time.
const WORKERS: usize = 3;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    art: Art,
    width: u32,
    height: u32,
}

struct Gallery {
    shelf: Shelf<Key, Arc<RenderImage>>,
    fetch: Fetch,
    /// Asked for in this frame and not ready. The last one asked is decoded first.
    wanted: Vec<Key>,
    loading: HashMap<Key, Task<()>>,
    failed: HashSet<Key>,
}

struct Shared(Rc<RefCell<Gallery>>);
impl Global for Shared {}

/// Must be called once, before any image is drawn.
pub fn init(fetch: Fetch, cx: &mut App) {
    cx.set_global(Shared(Rc::new(RefCell::new(Gallery {
        shelf: Shelf::new(BUDGET),
        fetch,
        wanted: Vec::new(),
        loading: HashMap::new(),
        failed: HashSet::new(),
    }))));
}

/// The image, once decoded, to cover `width` × `height` logical pixels. Asking for it starts the work.
pub fn get(art: &Art, width: f32, height: f32, window: &Window, cx: &App) -> Option<Arc<RenderImage>> {
    let scale = window.scale_factor();
    // Steps of 16 pixels: a poster that grows by a hair must not be decoded again.
    let step = |v: f32| ((v * scale / 16.).ceil() as u32).max(1) * 16;
    let key = Key { art: art.clone(), width: step(width), height: step(height) };
    let mut gallery = cx.try_global::<Shared>()?.0.borrow_mut();
    if let Some(image) = gallery.shelf.get(&key) {
        return Some(image.clone());
    }
    if !gallery.failed.contains(&key) && !gallery.loading.contains_key(&key) {
        gallery.wanted.push(key);
    }
    None
}

/// Forgets failures: the server is back.
pub fn retry(cx: &App) {
    if let Some(shared) = cx.try_global::<Shared>() {
        shared.0.borrow_mut().failed.clear();
    }
}

/// Memory used by decoded images, in bytes.
pub fn used(cx: &App) -> usize {
    cx.try_global::<Shared>().map_or(0, |shared| shared.0.borrow().shelf.used())
}

/// To be called once per frame, after the screen has asked for its images: frees what no longer fits and starts
/// decoding. What is no longer on screen is no longer waited for, so a fast scroll does not queue thousands of posters.
pub fn end_frame(window: &mut Window, cx: &mut App) {
    let Some(shared) = cx.try_global::<Shared>().map(|s| s.0.clone()) else { return };
    let freed = shared.borrow_mut().shelf.end_frame();
    for image in freed {
        // GPUI keeps the texture of every image it ever painted until told otherwise.
        cx.drop_image(image, Some(window));
    }
    start(&shared, window, cx);
}

fn start(shared: &Rc<RefCell<Gallery>>, window: &Window, cx: &mut App) {
    let mut gallery = shared.borrow_mut();
    let handle = window.window_handle();
    while gallery.loading.len() < WORKERS
        && let Some(key) = gallery.wanted.pop()
    {
        if gallery.loading.contains_key(&key) {
            continue;
        }
        let (fetch, wanted) = (gallery.fetch.clone(), key.clone());
        let decoded = cx.background_executor().spawn(async move {
            let part = if let Art::Part(_, part) = wanted.art { Some(part) } else { None };
            artwork::decode_part(&fetch(&wanted.art)?, part, wanted.width, wanted.height)
        });
        let (shared, name) = (shared.clone(), key.clone());
        let task = cx.spawn(async move |cx: &mut AsyncApp| {
            let decoded = decoded.await;
            let mut gallery = shared.borrow_mut();
            // The task ends here: dropping it from the map does not cancel anything that matters.
            if let Some(task) = gallery.loading.remove(&name) {
                task.detach();
            }
            match decoded.map(texture) {
                Ok(Some((image, bytes))) => _ = gallery.shelf.insert(name, image, bytes),
                Ok(None) => _ = gallery.failed.insert(name),
                Err(error) => {
                    log::debug!("an image cannot be shown: {error}");
                    gallery.failed.insert(name);
                }
            }
            drop(gallery);
            // The next frame asks again for what it still needs, and that starts the next ones.
            _ = handle.update(cx, |_, window, _| window.refresh());
        });
        gallery.loading.insert(key, task);
    }
    gallery.wanted.clear();
}

fn texture(pixels: Pixels) -> Option<(Arc<RenderImage>, usize)> {
    let bytes = pixels.bgra.len();
    let buffer = image::RgbaImage::from_raw(pixels.width, pixels.height, pixels.bgra)?;
    Some((Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])), bytes))
}

/// Paints `image` so that it covers the element, cropped around the centre, or the tile colour while it is missing.
pub fn cover(image: Option<Arc<RenderImage>>, radius: f32, theme: &Theme) -> impl IntoElement + Styled + use<> {
    cover_at(image, radius, 0.5, theme)
}

/// Same, choosing what stays when the image is too tall: 0 keeps the top.
pub fn cover_at(
    image: Option<Arc<RenderImage>>,
    radius: f32,
    keep: f32,
    theme: &Theme,
) -> impl IntoElement + Styled + use<> {
    let tile = theme.tile;
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| match &image {
            Some(image) => paint_cover(window, bounds, radius, keep, image),
            None => window.paint_quad(fill(bounds, tile).corner_radii(px(radius))),
        },
    )
    .size_full()
}

pub fn paint_cover(window: &mut Window, bounds: Bounds<Px>, radius: f32, keep: f32, image: &Arc<RenderImage>) {
    let natural = image.size(0);
    let (w, h) = (natural.width.0 as f32, natural.height.0.max(1) as f32);
    let ratio = (f32::from(bounds.size.width) / w).max(f32::from(bounds.size.height) / h);
    let whole = size(px(w * ratio), px(h * ratio));
    let at = point(
        bounds.origin.x - (whole.width - bounds.size.width) / 2.,
        bounds.origin.y - (whole.height - bounds.size.height) * keep,
    );
    let radii = Corners::all(px(radius.max(0.)));
    if let Err(error) = window.paint_image(bounds, Bounds::new(at, whole), radii, image.clone(), 0, false) {
        log::warn!("an image cannot be painted: {error}");
    }
}
