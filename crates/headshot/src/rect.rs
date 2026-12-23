// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

use serde::Serialize;

/// An axis-aligned box in frame pixels, with Android's RectF semantics.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
        Rect { left, top, right, bottom }
    }

    /// A square of side `size` about (cx, cy).
    pub fn square(cx: f32, cy: f32, size: f32) -> Rect {
        let h = 0.5 * size;
        Rect::new(cx - h, cy - h, cx + h, cy + h)
    }

    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    /// Android's RectF.centerX().
    pub fn center_x(&self) -> f32 {
        (self.left + self.right) * 0.5
    }

    pub fn center_y(&self) -> f32 {
        (self.top + self.bottom) * 0.5
    }

    /// The centre as the Android tracker computes it, from the left edge and half the
    /// width. It can differ from [`Rect::center_x`] in the last bit, and the tracker uses
    /// each where the phone does.
    pub fn mid_x(&self) -> f32 {
        self.left + 0.5 * self.width()
    }

    pub fn mid_y(&self) -> f32 {
        self.top + 0.5 * self.height()
    }

    /// The longer side.
    pub fn size(&self) -> f32 {
        self.width().max(self.height())
    }

    pub fn offset(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.left + dx, self.top + dy, self.right + dx, self.bottom + dy)
    }

    pub fn is_finite(&self) -> bool {
        self.left.is_finite() && self.top.is_finite() && self.right.is_finite() && self.bottom.is_finite()
    }

    pub fn intersects(&self, o: &Rect) -> bool {
        self.left < o.right && o.left < self.right && self.top < o.bottom && o.top < self.bottom
    }

    pub fn iou(&self, o: &Rect) -> f32 {
        let iw = self.right.min(o.right) - self.left.max(o.left);
        let ih = self.bottom.min(o.bottom) - self.top.max(o.top);
        if iw <= 0.0 || ih <= 0.0 {
            return 0.0;
        }
        let inter = iw * ih;
        let union = self.width() * self.height() + o.width() * o.height() - inter;
        if union <= 0.0 {
            0.0
        } else {
            inter / union
        }
    }

    /// Scaled about its centre.
    pub fn expand(&self, factor: f32) -> Rect {
        let (w, h) = (self.width() * factor, self.height() * factor);
        let (cx, cy) = (self.mid_x(), self.mid_y());
        Rect::new(cx - 0.5 * w, cy - 0.5 * h, cx + 0.5 * w, cy + 0.5 * h)
    }
}
