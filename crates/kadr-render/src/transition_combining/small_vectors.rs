//! Points and colours as small vectors, so that the Rust side of the
//! transitions reads like the shader it must agree with.

use std::ops::{Add, Mul, Sub};

/// A point, a direction or a size on the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Vec2 {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// A colour with premultiplied alpha, channels from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Vec4(pub(crate) [f32; 4]);

pub(crate) const fn vec2(x: f32, y: f32) -> Vec2 {
    Vec2 { x, y }
}

impl Vec2 {
    /// The same value on both axes.
    pub(crate) const fn both(value: f32) -> Self {
        vec2(value, value)
    }

    pub(crate) fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    pub(crate) fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    /// The product axis by axis.
    pub(crate) fn times(self, other: Self) -> Self {
        vec2(self.x * other.x, self.y * other.y)
    }

    /// The quotient axis by axis.
    pub(crate) fn over(self, other: Self) -> Self {
        vec2(self.x / other.x, self.y / other.y)
    }

    pub(crate) fn map(self, change: impl Fn(f32) -> f32) -> Self {
        vec2(change(self.x), change(self.y))
    }

    /// Turned by an angle given by its cosine and sine.
    pub(crate) fn turned(self, cosine: f32, sine: f32) -> Self {
        vec2(
            self.x * cosine - self.y * sine,
            self.x * sine + self.y * cosine,
        )
    }
}

impl Add for Vec2 {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        vec2(self.x + other.x, self.y + other.y)
    }
}

impl Sub for Vec2 {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        vec2(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f32> for Vec2 {
    type Output = Self;
    fn mul(self, factor: f32) -> Self {
        vec2(self.x * factor, self.y * factor)
    }
}

impl Vec4 {
    pub(crate) const TRANSPARENT: Self = Self([0.0; 4]);
    pub(crate) const BLACK: Self = Self([0.0, 0.0, 0.0, 1.0]);
    pub(crate) const WHITE: Self = Self([1.0; 4]);

    pub(crate) fn alpha(self) -> f32 {
        self.0[3]
    }

    /// The three colour channels changed, the alpha kept.
    pub(crate) fn map_rgb(self, change: impl Fn(f32) -> f32) -> Self {
        let [red, green, blue, alpha] = self.0;
        Self([change(red), change(green), change(blue), alpha])
    }
}

impl Add for Vec4 {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        let mut sum = self;
        for (channel, value) in sum.0.iter_mut().zip(other.0) {
            *channel += value;
        }
        sum
    }
}

impl Mul<f32> for Vec4 {
    type Output = Self;
    fn mul(self, factor: f32) -> Self {
        Self(self.0.map(|channel| channel * factor))
    }
}
