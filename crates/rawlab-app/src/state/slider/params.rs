//! The sliders of each Develop panel that has several: tone curve, detail, calibration,
//! effects and lens corrections.

/// A parametric tone curve control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveParam {
    Highlights,
    Lights,
    Darks,
    Shadows,
    SplitShadows,
    SplitMidtones,
    SplitHighlights,
}

/// A Detail panel slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailParam {
    Amount,
    Radius,
    Detail,
    Masking,
    Luminance,
    LuminanceDetail,
    LuminanceContrast,
    Color,
    ColorDetail,
    ColorSmoothness,
}

/// A Calibration panel slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalibrationParam {
    ShadowsTint,
    RedHue,
    RedSaturation,
    GreenHue,
    GreenSaturation,
    BlueHue,
    BlueSaturation,
}

/// An Effects panel slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectParam {
    VignetteAmount,
    VignetteMidpoint,
    VignetteRoundness,
    VignetteFeather,
    VignetteHighlights,
    GrainAmount,
    GrainSize,
    GrainRoughness,
}

/// A Lens Corrections slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LensParam {
    /// Profile tab amounts, 0..200.
    ProfileDistortion,
    ProfileVignetting,
    /// Manual tab.
    Distortion,
    Vignetting,
    Midpoint,
}
