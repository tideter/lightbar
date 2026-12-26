use image::{AnimationDecoder, ImageReader};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufReader, Cursor, Read};
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;

const SIZE: u32 = 144;
const MAX_INPUT: u64 = 16 * 1024 * 1024;
const MAX_FRAMES: usize = 96;

struct Frame {
    Pixels: Vec<u8>,
    Milliseconds: u32,
}

struct Asset {
    Frames: Vec<Frame>,
    Width: i32,
    Height: i32,
    Index: usize,
    Deadline: Option<Instant>,
    Bitmap: HBITMAP,
    Bits: *mut u8,
    Uploaded: usize,
}

impl Drop for Asset {
    fn drop(&mut self) {
        if !self.Bitmap.is_null() {
            unsafe { DeleteObject(self.Bitmap) };
        }
    }
}

thread_local! {
    static CACHE: RefCell<HashMap<String, Option<Asset>>> = RefCell::new(HashMap::new());
}

fn Limits() -> image::Limits {
    let mut Limits = image::Limits::default();
    Limits.max_image_width = Some(4096);
    Limits.max_image_height = Some(4096);
    Limits.max_alloc = Some(64 * 1024 * 1024);
    Limits
}

fn Raster(Image: image::RgbaImage, Milliseconds: u32) -> (Frame, i32, i32) {
    let (Width, Height) = Image.dimensions();
    let Scale = SIZE as f64 / Width.max(Height).max(1) as f64;
    let W = (Width as f64 * Scale).round().max(1.0) as u32;
    let H = (Height as f64 * Scale).round().max(1.0) as u32;
    let Image = image::imageops::resize(&Image, W, H, image::imageops::FilterType::Triangle);
    let mut Pixels = Image.into_raw();
    for Pixel in Pixels.chunks_exact_mut(4) {
        let Alpha = Pixel[3] as u16;
        Pixel.swap(0, 2);
        for Channel in &mut Pixel[..3] {
            *Channel = ((*Channel as u16 * Alpha + 127) / 255) as u8;
        }
    }
    (
        Frame {
            Pixels,
            Milliseconds,
        },
        W as i32,
        H as i32,
    )
}

fn Decode(Path: &Path) -> Option<(Vec<Frame>, i32, i32)> {
    let mut Bytes = Vec::new();
    std::fs::File::open(Path)
        .ok()?
        .take(MAX_INPUT + 1)
        .read_to_end(&mut Bytes)
        .ok()?;
    if Bytes.len() as u64 > MAX_INPUT {
        return None;
    }
    if Path.extension()?.eq_ignore_ascii_case("svg") {
        let mut Options = resvg::usvg::Options::default();
        Options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        Options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
        let Tree = resvg::usvg::Tree::from_data(&Bytes, &Options).ok()?;
        let Size = Tree.size();
        let Scale = SIZE as f32 / Size.width().max(Size.height());
        let Width = (Size.width() * Scale).round().clamp(1.0, SIZE as f32);
        let Height = (Size.height() * Scale).round().clamp(1.0, SIZE as f32);
        let mut Pixmap = resvg::tiny_skia::Pixmap::new(Width as u32, Height as u32)?;
        resvg::render(
            &Tree,
            resvg::tiny_skia::Transform::from_scale(Scale, Scale),
            &mut Pixmap.as_mut(),
        );
        let mut Pixels = Pixmap.take();
        for Pixel in Pixels.chunks_exact_mut(4) {
            Pixel.swap(0, 2);
        }
        return Some((
            vec![Frame {
                Pixels,
                Milliseconds: 0,
            }],
            Width as i32,
            Height as i32,
        ));
    }
    let Format = image::guess_format(&Bytes).ok()?;
    if Format == image::ImageFormat::Gif {
        let mut Decoder =
            image::codecs::gif::GifDecoder::new(BufReader::new(Cursor::new(Bytes))).ok()?;
        image::ImageDecoder::set_limits(&mut Decoder, Limits()).ok()?;
        let mut Frames = Vec::new();
        let (mut Width, mut Height) = (0, 0);
        for Item in Decoder.into_frames().take(MAX_FRAMES) {
            let Ok(Item) = Item else { break };
            let (Numerator, Denominator) = Item.delay().numer_denom_ms();
            let Milliseconds = (Numerator / Denominator.max(1)).clamp(20, 10_000);
            let (Frame, W, H) = Raster(Item.into_buffer(), Milliseconds);
            (Width, Height) = (W, H);
            Frames.push(Frame);
            if Frames.len() * (W * H * 4) as usize >= 2 * 1024 * 1024 {
                break;
            }
        }
        return (!Frames.is_empty()).then_some((Frames, Width, Height));
    }
    let mut Reader = ImageReader::with_format(Cursor::new(Bytes), Format);
    Reader.limits(Limits());
    let (Frame, Width, Height) = Raster(Reader.decode().ok()?.into_rgba8(), 0);
    Some((vec![Frame], Width, Height))
}

#[allow(dead_code)]
pub fn IsSupported(Path: &Path) -> bool {
    Decode(Path).is_some()
}

pub fn Clear() {
    CACHE.with(|Cache| Cache.borrow_mut().clear());
}

pub fn Pause() {
    CACHE.with(|Cache| {
        if let Ok(mut Cache) = Cache.try_borrow_mut() {
            for Asset in Cache.values_mut().flatten() {
                Asset.Deadline = None;
            }
        }
    });
}

pub unsafe fn Draw(Dc: HDC, Path: &str, Rect: RECT, Animate: bool) -> (bool, Option<u32>) {
    if Path.is_empty() || Rect.right <= Rect.left || Rect.bottom <= Rect.top {
        return (false, None);
    }
    CACHE.with(|Cache| {
        let Ok(mut Cache) = Cache.try_borrow_mut() else {
            return (false, None);
        };
        if Cache.len() >= 3 && !Cache.contains_key(Path) {
            Cache.clear();
        }
        let Asset = Cache.entry(Path.to_owned()).or_insert_with(|| {
            let (Frames, Width, Height) = Decode(std::path::Path::new(Path))?;
            let mut Info: BITMAPINFO = zeroed();
            Info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            Info.bmiHeader.biWidth = Width;
            Info.bmiHeader.biHeight = -Height;
            Info.bmiHeader.biPlanes = 1;
            Info.bmiHeader.biBitCount = 32;
            let mut Bits = null_mut();
            let Bitmap =
                CreateDIBSection(null_mut(), &Info, DIB_RGB_COLORS, &mut Bits, null_mut(), 0);
            (!Bitmap.is_null()).then_some(Asset {
                Frames,
                Width,
                Height,
                Index: 0,
                Deadline: None,
                Bitmap,
                Bits: Bits.cast(),
                Uploaded: usize::MAX,
            })
        });
        let Some(Asset) = Asset else {
            return (false, None);
        };
        let Now = Instant::now();
        if Animate && Asset.Frames.len() > 1 {
            if Asset.Deadline.is_some_and(|Due| Now >= Due) {
                Asset.Index = (Asset.Index + 1) % Asset.Frames.len();
                Asset.Deadline = None;
            }
            Asset.Deadline.get_or_insert_with(|| {
                Now + Duration::from_millis(Asset.Frames[Asset.Index].Milliseconds as u64)
            });
        } else {
            Asset.Deadline = None;
        }
        if Asset.Uploaded != Asset.Index {
            let Pixels = &Asset.Frames[Asset.Index].Pixels;
            std::ptr::copy_nonoverlapping(Pixels.as_ptr(), Asset.Bits, Pixels.len());
            Asset.Uploaded = Asset.Index;
        }
        let Scale = ((Rect.right - Rect.left) as f64 / Asset.Width as f64)
            .min((Rect.bottom - Rect.top) as f64 / Asset.Height as f64);
        let W = (Asset.Width as f64 * Scale).round().max(1.0) as i32;
        let H = (Asset.Height as f64 * Scale).round().max(1.0) as i32;
        let X = (Rect.left + Rect.right - W) / 2;
        let Y = (Rect.top + Rect.bottom - H) / 2;
        let Source = CreateCompatibleDC(Dc);
        if Source.is_null() {
            return (false, None);
        }
        let Previous = SelectObject(Source, Asset.Bitmap);
        let Blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let Drawn = AlphaBlend(
            Dc,
            X,
            Y,
            W,
            H,
            Source,
            0,
            0,
            Asset.Width,
            Asset.Height,
            Blend,
        ) != 0;
        SelectObject(Source, Previous);
        DeleteDC(Source);
        (
            Drawn,
            Asset
                .Deadline
                .map(|Due| Due.saturating_duration_since(Now).as_millis().max(10) as u32),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn DecodesLocalFormatsAndKeepsAspect() {
        let Directory = std::env::temp_dir().join(format!("lightbar-icons-{}", std::process::id()));
        std::fs::create_dir_all(&Directory).unwrap();
        let Picture = image::RgbaImage::from_pixel(16, 8, image::Rgba([228, 128, 40, 120]));
        for (Extension, Format) in [
            ("png", image::ImageFormat::Png),
            ("ico", image::ImageFormat::Ico),
            ("webp", image::ImageFormat::WebP),
            ("jpg", image::ImageFormat::Jpeg),
        ] {
            let Path = Directory.join(format!("test.{Extension}"));
            let Image = image::DynamicImage::ImageRgba8(Picture.clone());
            if Format == image::ImageFormat::Jpeg {
                Image.to_rgb8().save_with_format(&Path, Format).unwrap();
            } else {
                Image.save_with_format(&Path, Format).unwrap();
            }
            let (Frames, Width, Height) = Decode(&Path).unwrap();
            assert_eq!(Frames.len(), 1);
            assert_eq!(Width, 2 * Height);
            if Format != image::ImageFormat::Jpeg {
                assert_eq!(&Frames[0].Pixels[..4], &[19, 60, 107, 120]);
            }
            std::fs::remove_file(Path).unwrap();
        }
        let Path = Directory.join("test.svg");
        std::fs::write(&Path, r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="16"><rect width="32" height="16" fill="red"/></svg>"#).unwrap();
        assert_eq!(
            Decode(&Path).map(|(_, Width, Height)| (Width, Height)),
            Some((144, 72))
        );
        std::fs::remove_file(Path).unwrap();

        let Path = Directory.join("test.gif");
        let mut Encoder =
            image::codecs::gif::GifEncoder::new(std::fs::File::create(&Path).unwrap());
        for Color in [[10, 50, 180, 255], [210, 45, 28, 255]] {
            let Frame = image::Frame::from_parts(
                image::RgbaImage::from_pixel(16, 8, image::Rgba(Color)),
                0,
                0,
                image::Delay::from_numer_denom_ms(90, 1),
            );
            Encoder.encode_frame(Frame).unwrap();
        }
        drop(Encoder);
        let (Frames, Width, Height) = Decode(&Path).unwrap();
        assert_eq!(Frames.len(), 2);
        assert_eq!(Width, 2 * Height);
        assert_eq!(Frames[0].Milliseconds, 90);
        assert_ne!(Frames[0].Pixels, Frames[1].Pixels);
        std::fs::remove_file(Path).unwrap();
        std::fs::remove_dir(Directory).unwrap();
    }
}
