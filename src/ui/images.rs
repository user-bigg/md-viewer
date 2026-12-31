use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_app_kit::NSImage;
use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFURL};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSDictionary, NSNumber, NSSize, NSString};
use objc2_image_io::{
    CGImageSource, kCGImagePropertyOrientation, kCGImagePropertyPixelHeight, kCGImagePropertyPixelWidth,
    kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
    kCGImageSourceShouldCache, kCGImageSourceShouldCacheImmediately, kCGImageSourceThumbnailMaxPixelSize,
};

use super::{
    film::{Film, Reel},
    theme,
};
use crate::core::{film, svg, volumes};

const CACHE_BYTES: usize = 64 << 20;
const VECTOR_FILE_BYTES: u64 = 5 << 20;
const VECTOR_PAGE_BYTES: u64 = 100 << 20;
const MOST_PIXELS: f64 = 268_435_456.0;
const MOST_REELS: usize = 4;
const MOST_FILM_PIXELS: f64 = 16_777_216.0;
const PIXEL_BYTES: usize = 8;
const RETINA_SCALE: f64 = 2.0;
const PIXEL_STEP: f64 = 512.0;

#[derive(Default)]
pub struct Images {
    folder: PathBuf,
    pictures: RefCell<HashMap<String, Option<Rc<Picture>>>>,
    cache: Rc<Cache>,
}

pub struct Picture {
    path: PathBuf,
    size: NSSize,
    is_vector: bool,
    is_film: Cell<Option<bool>>,
    frame: Rc<Cell<usize>>,
    cache: Rc<Cache>,
}

#[derive(Default)]
struct Cache {
    images: RefCell<VecDeque<Cached>>,
    reels: RefCell<VecDeque<(PathBuf, Rc<Reel>)>>,
}

struct Cached {
    path: PathBuf,
    image: Retained<NSImage>,
    pixels: f64,
    bytes: usize,
}

impl Images {
    pub fn new(folder: &Path) -> Self {
        let mut images = Self::default();
        folder.clone_into(&mut images.folder);
        images
    }

    pub fn get(&self, source: &str) -> Option<Rc<Picture>> {
        self.pictures
            .borrow_mut()
            .entry(source.to_owned())
            .or_insert_with(|| self.find(source).map(Rc::new))
            .clone()
    }

    fn find(&self, source: &str) -> Option<Picture> {
        if source.contains("://") || source.contains('\0') {
            return None;
        }
        let source = NSString::from_str(source);
        let source = source.stringByRemovingPercentEncoding().unwrap_or(source);
        self.open(
            &volumes::local_file(&self.folder, &source.to_string())?,
            VECTOR_FILE_BYTES,
        )
    }

    pub fn page(path: &Path) -> Option<Picture> {
        Self::default().open(path, VECTOR_PAGE_BYTES)
    }

    fn open(&self, path: &Path, limit: u64) -> Option<Picture> {
        let path = path.to_owned();
        let raster = raster_size(&path);
        let size = raster.or_else(|| vector_image(&path, limit).map(|image| image.size()))?;
        let is_small = raster.is_none() || size.width * size.height <= MOST_PIXELS;
        (size.width > 0.0 && size.height > 0.0 && is_small).then(|| Picture {
            path,
            size,
            is_vector: raster.is_none(),
            is_film: Cell::new(None),
            frame: Rc::default(),
            cache: self.cache.clone(),
        })
    }
}

impl Drop for Images {
    fn drop(&mut self) {
        self.cache.clear();
    }
}

impl Cache {
    fn clear(&self) {
        self.images.borrow_mut().clear();
        self.reels.borrow_mut().clear();
    }

    fn reel(&self, path: &Path) -> Rc<Reel> {
        let mut reels = self.reels.borrow_mut();
        let known = reels.iter().position(|(known, _)| known == path);
        let known = known.and_then(|index| reels.remove(index));
        let reel = known.map_or_else(
            || Rc::new(Reel::new(path, MOST_FILM_PIXELS as usize)),
            |(_, reel)| reel,
        );
        reels.push_back((path.to_owned(), reel.clone()));
        if reels.len() > MOST_REELS {
            reels.pop_front();
        }
        reel
    }

    fn keep(&self, added: Cached) {
        let mut images = self.images.borrow_mut();
        images.retain(|cached| cached.path != added.path);
        images.push_back(added);
        while images.len() > 1 && images.iter().map(|cached| cached.bytes).sum::<usize>() > CACHE_BYTES {
            images.pop_front();
        }
    }
}

impl Picture {
    pub fn is_film(&self) -> bool {
        if let Some(is_film) = self.is_film.get() {
            return is_film;
        }
        let is_film = !self.is_vector
            && self.size.width * self.size.height <= MOST_FILM_PIXELS
            && film::is_film(&self.path);
        self.is_film.set(Some(is_film));
        is_film
    }

    pub fn play(&self, redraw: impl Fn() + 'static) -> Film {
        let (path, size) = (self.path.clone(), self.size);
        let (frame, cache) = (self.frame.clone(), self.cache.clone());
        let reel = self.cache.reel(&self.path);
        Film::play(&reel, move |index, image| {
            frame.set(index);
            cache.keep(Cached {
                path: path.clone(),
                image: NSImage::initWithCGImage_size(NSImage::alloc(), image, size),
                pixels: f64::INFINITY,
                bytes: CGImage::bytes_per_row(Some(image)) * CGImage::height(Some(image)),
            });
            redraw();
        })
    }

    pub fn frame(&self) -> usize {
        self.frame.get()
    }

    pub fn forget(&self) {
        self.cache.clear();
    }

    pub fn size(&self) -> NSSize {
        self.size
    }

    pub fn fit(&self, width: f64) -> NSSize {
        let scale = (width / self.size.width)
            .min(theme::IMAGE_MAX_HEIGHT / self.size.height)
            .min(1.0);
        NSSize::new(
            (self.size.width * scale).round().max(1.0),
            (self.size.height * scale).round().max(1.0),
        )
    }

    fn pixels(&self, zoom: f64, shown: NSSize) -> f64 {
        let usual = self.fit(theme::COLUMN_WIDTH);
        let sharp = |size: NSSize| size.width.max(size.height) * RETINA_SCALE * zoom.max(1.0);
        let wanted = match sharp(shown) > sharp(usual) {
            true => (sharp(shown) / PIXEL_STEP).ceil() * PIXEL_STEP,
            false => sharp(usual),
        };
        wanted.min(self.size.width.max(self.size.height)).ceil()
    }

    pub fn image(&self, zoom: f64, shown: NSSize) -> Option<Retained<NSImage>> {
        let pixels = if self.is_vector {
            0.0
        } else {
            self.pixels(zoom, shown)
        };
        let scale = RETINA_SCALE * zoom.max(1.0);
        let drawn = match self.is_vector {
            true => (shown.width * shown.height * scale * scale) as usize * PIXEL_BYTES,
            false => 0,
        };
        let mut images = self.cache.images.borrow_mut();
        if let Some(index) = images.iter().position(|cached| cached.path == self.path) {
            let mut cached = images.remove(index)?;
            cached.bytes = cached.bytes.max(drawn);
            if cached.pixels >= pixels {
                let image = cached.image.clone();
                images.push_back(cached);
                return Some(image);
            }
        }
        let (image, bytes) = if self.is_vector {
            (vector_image(&self.path, VECTOR_PAGE_BYTES)?, drawn)
        } else {
            self.thumbnail(pixels)?
        };
        drop(images);
        self.cache.keep(Cached {
            path: self.path.clone(),
            image: image.clone(),
            pixels,
            bytes,
        });
        Some(image)
    }

    fn thumbnail(&self, pixels: f64) -> Option<(Retained<NSImage>, usize)> {
        let size = self.fit(theme::COLUMN_WIDTH);
        let pixels = NSNumber::new_f64(pixels);
        let yes = NSNumber::new_bool(true);
        let options = unsafe {
            [
                (kCGImageSourceCreateThumbnailFromImageAlways, &*yes),
                (kCGImageSourceCreateThumbnailWithTransform, &*yes),
                (kCGImageSourceShouldCacheImmediately, &*yes),
                (kCGImageSourceThumbnailMaxPixelSize, &*pixels),
            ]
        };
        let source = open(&self.path)?;
        let image = with_options(&options, |options| unsafe {
            source.thumbnail_at_index(0, Some(options))
        })?;
        let bytes = CGImage::bytes_per_row(Some(&image)) * CGImage::height(Some(&image));
        Some((
            NSImage::initWithCGImage_size(NSImage::alloc(), &image, size),
            bytes,
        ))
    }
}

fn open(path: &Path) -> Option<CFRetained<CGImageSource>> {
    let url = CFURL::from_file_path(path)?;
    let no = NSNumber::new_bool(false);
    let options = [(unsafe { kCGImageSourceShouldCache }, &*no)];
    with_options(&options, |options| unsafe {
        CGImageSource::with_url(&url, Some(options))
    })
}

fn raster_size(path: &Path) -> Option<NSSize> {
    let properties = unsafe { open(path)?.properties_at_index(0, None) }?;
    let properties: *const CFDictionary = &*properties;
    let properties = unsafe { &*properties.cast::<NSDictionary<NSString, AnyObject>>() };
    let number = |key: &CFString| {
        let value = properties.objectForKey(as_string(key))?;
        Some(value.downcast::<NSNumber>().ok()?.as_f64())
    };
    let (width, height, orientation) = unsafe {
        (
            number(kCGImagePropertyPixelWidth)?,
            number(kCGImagePropertyPixelHeight)?,
            number(kCGImagePropertyOrientation).unwrap_or(1.0),
        )
    };
    let is_turned = orientation >= 5.0;
    Some(if is_turned {
        NSSize::new(height, width)
    } else {
        NSSize::new(width, height)
    })
}

fn vector_image(path: &Path, limit: u64) -> Option<Retained<NSImage>> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(extension.as_str(), "svg" | "pdf") || path.metadata().ok()?.len() > limit {
        return None;
    }
    let is_reasonable =
        || fs::read(path).is_ok_and(|bytes| svg::is_reasonable(&String::from_utf8_lossy(&bytes)));
    if extension == "svg" && !is_reasonable() {
        return None;
    }
    NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(path.to_str()?))
}

fn with_options<T>(options: &[(&CFString, &NSNumber)], call: impl FnOnce(&CFDictionary) -> T) -> T {
    let keys: Vec<&NSString> = options.iter().map(|(key, _)| as_string(key)).collect();
    let values: Vec<&NSNumber> = options.iter().map(|(_, value)| *value).collect();
    let options = NSDictionary::from_slices(&keys, &values);
    let options: *const NSDictionary<NSString, NSNumber> = &*options;
    call(unsafe { &*options.cast::<CFDictionary>() })
}

fn as_string(text: &CFString) -> &NSString {
    let text: *const CFString = text;
    unsafe { &*text.cast::<NSString>() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_only_the_pixels_it_shows() {
        let images = Images::new(Path::new("docs/assets"));
        let picture = images.get("earthrise.jpg").unwrap();
        assert_eq!(picture.size, NSSize::new(1280.0, 1280.0));
        assert_eq!(picture.fit(640.0), NSSize::new(420.0, 420.0));
        let shown = picture.fit(640.0);
        let (_, bytes) = picture.thumbnail(picture.pixels(1.0, shown)).unwrap();
        assert!(bytes <= 840 * 840 * 4 + 840 * 64, "{bytes} bytes");

        assert_eq!(picture.pixels(1.25, shown), 1050.0);
        assert_eq!(
            picture.pixels(1.0, picture.fit(200.0)),
            840.0,
            "a narrow column needs no other copy"
        );
        assert_eq!(picture.pixels(2.5, shown), 1280.0, "never more than the file has");
        let cached = |images: &Images| images.cache.images.borrow()[0].pixels;
        picture.image(1.0, shown).unwrap();
        assert_eq!(cached(&images), 840.0);
        picture.image(2.5, shown).unwrap();
        assert_eq!(cached(&images), 1280.0);
        picture.image(1.0, shown).unwrap();
        assert_eq!(cached(&images), 1280.0, "a sharper copy is good for less zoom");
        assert_eq!(images.cache.images.borrow().len(), 1);
    }

    #[test]
    fn drawings_count_and_leave_with_the_page() {
        let folder = std::env::temp_dir().join(format!("mdv-images-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let source = "<svg xmlns='http://www.w3.org/2000/svg' width='1200' height='800'></svg>";
        let images = Images::new(&folder);
        let pictures: Vec<_> = (0..20)
            .map(|index| {
                let name = format!("{index}.svg");
                fs::write(folder.join(&name), source).unwrap();
                let picture = images.get(&name).unwrap();
                picture.image(1.0, picture.fit(640.0)).unwrap();
                picture
            })
            .collect();
        let kept = pictures[0].cache.images.borrow().len();
        assert!((2..15).contains(&kept), "{kept} drawings stay in memory");
        drop(images);
        let left = pictures[0].cache.images.borrow().len();
        assert_eq!(left, 0, "a closed page keeps no drawings");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn refuses_addresses_and_other_files() {
        let images = Images::new(Path::new("docs"));
        assert!(images.get("example.md").is_none());
    }
}
