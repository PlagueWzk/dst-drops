use serde_json::Value;
use std::{ptr, sync::mpsc, thread};
use windows::Win32::{
    Graphics::{Gdi::HDC, GdiPlus as gp},
    System::Com::IStream,
    UI::Shell::SHCreateMemStream,
};

struct Image {
    raw: *mut gp::GpImage,
    // GDI+ may read the stream until the image is disposed.
    _stream: IStream,
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            gp::GdipDisposeImage(self.raw);
        }
    }
}

#[derive(Default)]
pub(super) struct Artwork {
    token: usize,
    urls: Value,
    pending: Option<mpsc::Receiver<(usize, Vec<u8>)>>,
    images: [Option<Image>; 3],
}

impl Artwork {
    pub fn update(&mut self, urls: &Value, refresh: bool) -> bool {
        let changed = self.urls != *urls;
        if changed || refresh {
            if changed {
                self.images = Default::default();
                self.urls = urls.clone();
            }
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            for (index, image) in self.images.iter().enumerate() {
                if image.is_none()
                    && let Some(url) = urls[index].as_str()
                {
                    let url = url.to_owned();
                    let tx = tx.clone();
                    thread::spawn(move || {
                        if let Ok(bytes) = crate::download(&url) {
                            let _ = tx.send((index, bytes));
                        }
                    });
                }
            }
        }
        let Some(rx) = &self.pending else {
            return changed;
        };
        let mut repaint = changed;
        for (index, bytes) in rx.try_iter() {
            unsafe {
                if self.token == 0 {
                    let options = gp::GdiplusStartupInput {
                        GdiplusVersion: 1,
                        ..Default::default()
                    };
                    if gp::GdiplusStartup(&mut self.token, &options, ptr::null_mut()) != gp::Ok {
                        break;
                    }
                }
                let mut raw = ptr::null_mut();
                if let Some(stream) = SHCreateMemStream(Some(&bytes))
                    && gp::GdipLoadImageFromStream(&stream, &mut raw) == gp::Ok
                {
                    self.images[index] = Some(Image {
                        raw,
                        _stream: stream,
                    });
                    repaint = true;
                }
            }
        }
        repaint
    }

    pub fn draw(&self, index: usize, dc: HDC, x: i32, y: i32, size: i32) -> bool {
        let Some(image) = &self.images[index] else {
            return false;
        };
        unsafe {
            let mut graphics = ptr::null_mut();
            if gp::GdipCreateFromHDC(dc, &mut graphics) != gp::Ok {
                return false;
            }
            gp::GdipSetInterpolationMode(graphics, gp::InterpolationModeHighQualityBicubic);
            let drawn = gp::GdipDrawImageRectI(graphics, image.raw, x, y, size, size) == gp::Ok;
            gp::GdipDeleteGraphics(graphics);
            drawn
        }
    }
}

impl Drop for Artwork {
    fn drop(&mut self) {
        self.images = Default::default();
        if self.token != 0 {
            unsafe {
                gp::GdiplusShutdown(self.token);
            }
        }
    }
}
