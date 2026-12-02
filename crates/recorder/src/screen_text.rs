//! Reading text off the screen with Windows' own text recognition
//! (Windows.Media.Ocr), for TFT's shop: small rectangles of the primary
//! screen are copied (at twice their size, as dark text on white, which the
//! recogniser reads best) and recognised. Nothing is read from the game
//! itself, only what is on the screen.

use crate::{Error, Result};

/// A rectangle as fractions of the primary screen: x, y, width, height.
pub type Rect = (f32, f32, f32, f32);

pub struct ScreenText {
    #[cfg(windows)]
    engine: windows::Media::Ocr::OcrEngine,
}

#[cfg(not(windows))]
impl ScreenText {
    pub fn new() -> Result<Self> {
        Err(Error::Unsupported)
    }

    pub fn read(&self, _rects: &[Rect]) -> Result<Vec<String>> {
        Err(Error::Unsupported)
    }

    pub fn read_pixels(&self, _bgra: &[u8], _width: u32, _height: u32) -> Result<String> {
        Err(Error::Unsupported)
    }
}

#[cfg(windows)]
impl ScreenText {
    /// A recogniser for the user's languages. Call on the thread that reads.
    pub fn new() -> Result<Self> {
        use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
        unsafe {
            // Already initialised (in either mode) is fine.
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let engine = windows::Media::Ocr::OcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|source| Error::Windows { context: "text recognition is not available", source })?;
        Ok(ScreenText { engine })
    }

    /// The text in each rectangle (empty where there is none).
    pub fn read(&self, rects: &[Rect]) -> Result<Vec<String>> {
        let (sw, sh) = screen_size();
        rects
            .iter()
            .map(|&(x, y, w, h)| {
                let px = ((x * sw as f32) as i32, (y * sh as f32) as i32, ((w * sw as f32) as i32).max(1), ((h * sh as f32) as i32).max(1));
                let (pixels, width, height) = grab(px, 2)?;
                self.recognise(&pixels, width, height)
            })
            .collect()
    }

    /// The text in a picture (BGRA pixels), e.g. a frame cut out of a video.
    pub fn read_pixels(&self, bgra: &[u8], width: u32, height: u32) -> Result<String> {
        let mut px = bgra.to_vec();
        dark_on_white(&mut px);
        self.recognise(&px, width as i32, height as i32)
    }

    fn recognise(&self, bgra: &[u8], width: i32, height: i32) -> Result<String> {
        use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
        use windows::Storage::Streams::DataWriter;
        let ctx = |context: &'static str| move |source| Error::Windows { context, source };
        let writer = DataWriter::new().map_err(ctx("text recognition buffer"))?;
        writer.WriteBytes(bgra).map_err(ctx("text recognition buffer"))?;
        let buffer = writer.DetachBuffer().map_err(ctx("text recognition buffer"))?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, width, height).map_err(ctx("text recognition image"))?;
        let result = self.engine.RecognizeAsync(&bitmap).map_err(ctx("text recognition"))?.join().map_err(ctx("text recognition"))?;
        Ok(result.Text().map_err(ctx("text recognition"))?.to_string_lossy())
    }
}

#[cfg(windows)]
fn screen_size() -> (i32, i32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    unsafe { (GetSystemMetrics(SM_CXSCREEN).max(1), GetSystemMetrics(SM_CYSCREEN).max(1)) }
}

/// Copy a rectangle of the primary screen, `scale` times larger, as BGRA
/// pixels turned into dark text on a white background.
#[cfg(windows)]
fn grab((x, y, w, h): (i32, i32, i32, i32), scale: i32) -> Result<(Vec<u8>, i32, i32)> {
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
    };
    let (ow, oh) = (w * scale, h * scale);
    let mut pixels = vec![0u8; (ow * oh * 4) as usize];
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err(Error::Other("could not read the screen".into()));
        }
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, ow, oh);
        let old = SelectObject(mem, bmp.into());
        SetStretchBltMode(mem, HALFTONE);
        let copied = StretchBlt(mem, 0, 0, ow, oh, Some(screen), x, y, w, h, SRCCOPY).as_bool();
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: ow,
                biHeight: -oh, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = GetDIBits(mem, bmp, 0, oh as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if !copied || lines == 0 {
            return Err(Error::Other("could not copy the screen".into()));
        }
    }
    dark_on_white(&mut pixels);
    Ok((pixels, ow, oh))
}

/// Bright text on a dark background becomes dark text on white, which the
/// recogniser reads best.
#[cfg(windows)]
fn dark_on_white(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        let light = px[0].max(px[1]).max(px[2]) as i32;
        let v = (255 - ((light - 70) * 2).clamp(0, 255)) as u8;
        px[0] = v;
        px[1] = v;
        px[2] = v;
        px[3] = 255;
    }
}
