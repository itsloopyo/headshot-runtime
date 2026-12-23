// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

//! A frame's colour, for an app that shows the picture the tracker reads.

use zune_jpeg::zune_core::colorspace::ColorSpace;

use crate::picture::{decode_jpeg, fourcc, Encoding};

/// A frame as the camera sent it, in the driver's memory.
pub struct Raw<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) pixelformat: u32,
    pub(crate) size: (usize, usize),
    pub(crate) stride: usize,
}

impl Raw<'_> {
    /// Copies the frame over `picture`, whose memory is used again: of a Motion JPEG frame, its
    /// compressed bytes.
    pub fn copy_to(&self, picture: &mut Picture) {
        picture.data.clear();
        picture.data.extend_from_slice(self.data);
        picture.pixelformat = self.pixelformat;
        picture.size = self.size;
        picture.stride = self.stride;
    }
}

/// A copy of a frame as the camera sent it. A new one is empty, with no colour to give.
#[derive(Debug, Clone, Default)]
pub struct Picture {
    data: Vec<u8>,
    pixelformat: u32,
    size: (usize, usize),
    stride: usize,
    /// A JPEG's pixels, three bytes each, kept for the next.
    pixels: Vec<u8>,
}

/// A JPEG's numbers run over the whole byte; a video frame's brightness from 16 to 235 and its
/// colour from 16 to 240.
const fn video_range(from: usize, span: usize) -> [u8; 256] {
    let mut out = [0; 256];
    let mut v = 0;
    while v < 256 {
        out[v] = (from + (v * span + 127) / 255) as u8;
        v += 1;
    }
    out
}

const LUMA: [u8; 256] = video_range(16, 219);
const CHROMA: [u8; 256] = video_range(16, 224);

impl Picture {
    /// Width and height of what [`nv12`](Picture::nv12) gives: the frame's, less the last column or
    /// row of an odd one, as NV12 halves both for its colour.
    pub fn size(&self) -> (usize, usize) {
        (self.size.0 & !1, self.size.1 & !1)
    }

    /// Writes the frame over `out` as NV12, tightly packed: brightness, then blue and red
    /// difference in turn at half the width and height, in the range and matrix of standard
    /// definition video (BT.601). Err says why there is no whole picture in it.
    pub fn nv12(&mut self, out: &mut Vec<u8>) -> Result<(), String> {
        let (w, h) = self.size();
        if w == 0 || h == 0 {
            return Err("an empty picture".into());
        }
        out.resize(w * h / 2 * 3, 0);
        let (luma, chroma) = out.split_at_mut(w * h);
        match Encoding::of(self.pixelformat) {
            Some(Encoding::Jpeg) => self.jpeg(luma, chroma),
            Some(Encoding::Yuyv) => self.packed(luma, chroma, 0),
            Some(Encoding::Uyvy) => self.packed(luma, chroma, 1),
            Some(Encoding::Plane) => self.planar(luma, chroma),
            None => Err("a frame in an encoding this crate does not read".into()),
        }
    }

    fn jpeg(&mut self, luma: &mut [u8], chroma: &mut [u8]) -> Result<(), String> {
        let (full_w, full_h) = self.size;
        self.pixels.resize(full_w * full_h * 3, 0);
        let (data, pixels) = (&self.data, &mut self.pixels);
        // (In a build that unwinds, a decoder that panics on a damaged frame costs that frame alone.)
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode_jpeg(data, (full_w, full_h), ColorSpace::YCbCr, pixels)))
            .unwrap_or_else(|_| Err("the JPEG decoder failed on it".into()))?;
        let w = self.size().0;
        for (out, row) in luma.chunks_exact_mut(w).zip(self.pixels.chunks_exact(full_w * 3)) {
            out.iter_mut().zip(row.chunks_exact(3)).for_each(|(o, p)| *o = LUMA[usize::from(p[0])]);
        }
        for (out, rows) in chroma.chunks_exact_mut(w).zip(self.pixels.chunks_exact(full_w * 6)) {
            let (top, bottom) = rows.split_at(full_w * 3);
            for ((o, a), b) in out.chunks_exact_mut(2).zip(top.chunks_exact(6)).zip(bottom.chunks_exact(6)) {
                for c in 0..2 {
                    let sum: u32 = [a[c + 1], a[c + 4], b[c + 1], b[c + 4]].into_iter().map(u32::from).sum();
                    o[c] = CHROMA[(sum as usize + 2) / 4];
                }
            }
        }
        Ok(())
    }

    /// Two bytes a pixel, `first` the place of a pixel's brightness, the other its colour, blue
    /// and red difference by turns.
    fn packed(&self, luma: &mut [u8], chroma: &mut [u8], first: usize) -> Result<(), String> {
        let (w, h) = self.size();
        let stride = self.stride.max(self.size.0 * 2);
        self.holds(stride * (h - 1) + w * 2)?;
        for (out, row) in luma.chunks_exact_mut(w).zip(self.data.chunks(stride)) {
            out.iter_mut().zip(row.chunks_exact(2)).for_each(|(o, p)| *o = p[first]);
        }
        for (out, rows) in chroma.chunks_exact_mut(w).zip(self.data.chunks(stride * 2)) {
            let (top, bottom) = rows.split_at(stride);
            for ((o, a), b) in out.iter_mut().zip(top.chunks_exact(2)).zip(bottom.chunks_exact(2)) {
                *o = (u16::from(a[1 - first]) + u16::from(b[1 - first])).div_ceil(2) as u8;
            }
        }
        Ok(())
    }

    /// Brightness first, then the colour each format has its own way, or none.
    fn planar(&self, luma: &mut [u8], chroma: &mut [u8]) -> Result<(), String> {
        const NV12: u32 = fourcc(b"NV12");
        const NV21: u32 = fourcc(b"NV21");
        const YU12: u32 = fourcc(b"YU12");
        let (w, h) = self.size();
        let full_h = self.size.1;
        let stride = self.stride.max(self.size.0);
        self.holds(stride * (h - 1) + w)?;
        for (out, row) in luma.chunks_exact_mut(w).zip(self.data.chunks(stride)) {
            out.copy_from_slice(&row[..w]);
        }
        let after = stride * full_h;
        match self.pixelformat {
            NV12 | NV21 => {
                self.holds(after + stride * (h / 2 - 1) + w)?;
                for (out, row) in chroma.chunks_exact_mut(w).zip(self.data[after..].chunks(stride)) {
                    out.copy_from_slice(&row[..w]);
                    if self.pixelformat == NV21 {
                        out.chunks_exact_mut(2).for_each(|p| p.swap(0, 1));
                    }
                }
            }
            YU12 => {
                let half = stride / 2;
                let red = after + half * full_h.div_ceil(2);
                self.holds(red + half * (h / 2 - 1) + w / 2)?;
                let planes = self.data[after..].chunks(half).zip(self.data[red..].chunks(half));
                for (out, (u, v)) in chroma.chunks_exact_mut(w).zip(planes) {
                    out.chunks_exact_mut(2).zip(u.iter().zip(v)).for_each(|(o, (u, v))| o.copy_from_slice(&[*u, *v]));
                }
            }
            _ => chroma.fill(128),
        }
        Ok(())
    }

    fn holds(&self, need: usize) -> Result<(), String> {
        if self.data.len() < need {
            return Err(format!("{} bytes, too few for {}x{}", self.data.len(), self.size.0, self.size.1));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nv12(format: &[u8; 4], size: (usize, usize), stride: usize, data: &[u8]) -> Result<Vec<u8>, String> {
        let mut picture = Picture::default();
        Raw { data, pixelformat: fourcc(format), size, stride }.copy_to(&mut picture);
        let mut out = vec![9; 99];
        picture.nv12(&mut out).map(|()| out)
    }

    #[test]
    fn each_raw_encoding_gives_the_same_picture() {
        let want = [1, 2, 3, 4, 50, 60];
        assert_eq!(nv12(b"YUYV", (2, 2), 6, &[1, 49, 2, 59, 7, 7, 3, 51, 4, 61]).unwrap(), want);
        assert_eq!(nv12(b"UYVY", (2, 2), 4, &[50, 1, 60, 2, 50, 3, 60, 4]).unwrap(), want);
        assert_eq!(nv12(b"NV12", (2, 2), 4, &[1, 2, 7, 7, 3, 4, 7, 7, 50, 60]).unwrap(), want);
        assert_eq!(nv12(b"NV21", (2, 2), 2, &[1, 2, 3, 4, 60, 50]).unwrap(), want);
        assert_eq!(nv12(b"YU12", (2, 2), 2, &[1, 2, 3, 4, 50, 60]).unwrap(), want);
        assert_eq!(nv12(b"GREY", (2, 2), 2, &[1, 2, 3, 4]).unwrap(), [1, 2, 3, 4, 128, 128]);
    }

    #[test]
    fn a_planar_picture_s_colour_is_found_past_its_padding() {
        // 4x4, rows 6 bytes apart, the colour planes' 3.
        let mut data = Vec::new();
        for y in 0..4u8 {
            data.extend_from_slice(&[y, y, y, y, 99, 99]);
        }
        data.extend_from_slice(&[10, 11, 99, 12, 13, 99, 20, 21, 99, 22, 23]);
        let out = nv12(b"YU12", (4, 4), 6, &data).unwrap();
        assert_eq!(out[..16], [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3]);
        assert_eq!(out[16..], [10, 20, 11, 21, 12, 22, 13, 23]);
    }

    #[test]
    fn an_odd_picture_loses_its_last_column_and_row() {
        let out = nv12(b"GREY", (3, 3), 3, &[1, 2, 3, 4, 5, 6, 7, 8, 9]).unwrap();
        assert_eq!(out, [1, 2, 4, 5, 128, 128]);
    }

    #[test]
    fn a_frame_cut_short_is_refused() {
        for (format, whole) in [(b"YUYV", 8), (b"UYVY", 8), (b"NV12", 6), (b"NV21", 6), (b"YU12", 6), (b"GREY", 4)] {
            assert!(nv12(format, (2, 2), 0, &vec![0; whole]).is_ok());
            assert!(nv12(format, (2, 2), 0, &vec![0; whole - 1]).is_err());
        }
        assert!(nv12(b"MJPG", (2, 2), 0, &[0xff, 0xd8, 0xff]).is_err());
        assert!(nv12(b"H264", (2, 2), 0, &[0; 99]).is_err());
        assert!(Picture::default().nv12(&mut Vec::new()).is_err());
    }

    #[test]
    fn a_jpeg_s_colour_comes_out_in_video_range() {
        // 16x16 of red (254, 0, 0), as Pillow 12 writes it at quality 95 with its colour halved.
        let out = nv12(b"MJPG", (16, 16), 0, RED).unwrap();
        // BT.601: Y 81, Cb 90, Cr 240.
        for (at, want) in [(0, 81), (255, 81), (256, 90), (257, 240), (382, 90), (383, 240)] {
            assert!(out[at].abs_diff(want) <= 2, "byte {at} is {}, not {want}", out[at]);
        }
    }

    const RED: &[u8] = include_bytes!("../tests/red.jpg");
}
