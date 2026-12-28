pub const DISPLACEMENT_MAT: usize = 0;
pub const INNER_REFRACTION_AMOUNT: usize = 4;
pub const INNER_REFRACTION_INV_HEIGHT: usize = 5;
pub const OUTER_REFRACTION_AMOUNT: usize = 6;
pub const OUTER_REFRACTION_INV_HEIGHT: usize = 7;
pub const REFRACTION_THRESHOLD0: usize = 8;
pub const REFRACTION_THRESHOLD1: usize = 9;
pub const BLUR_RADIUS: usize = 10;
pub const EDGE_BLEED_BLUR_RADIUS: usize = 11;
pub const EDGE_BLEED_AMOUNT: usize = 12;
pub const EDGE_BLEED_INV_HEIGHT: usize = 13;
pub const SHADOW_AMOUNT: usize = 14;
pub const SHADOW_INV_HEIGHT: usize = 15;
pub const SHADOW_OFFSET: usize = 16;
pub const SHADOW_BLUR_RADIUS: usize = 18;
pub const SHADOW_INV_RADIUS: usize = 19;
pub const FACE_CM0: usize = 20;
pub const BLEED_CM0: usize = 32;
pub const SHADOW_CM0: usize = 44;
pub const SHADOW_CONTRIBUTION: usize = 56;
pub const SHADOW_FACE_OPACITY: usize = 57;
pub const BLUR_ALPHA0: usize = 58;
pub const BLUR_DIST0: usize = 62;
pub const EDGE_BLEED_DIST0: usize = 66;
pub const EDGE_BLEED_DIST1: usize = 67;
pub const EDGE_BLEED_OPACITY: usize = 68;
pub const FACE_OPACITY: usize = 69;
pub const BLEED_DARKEN: usize = 70;
pub const SHADOW_DIST_OFFSET: usize = 72;
pub const SHADOW_OPACITY: usize = 73;
pub const REFRACTION_OPACITY: usize = 74;
pub const HOLDING_TONE_OPACITY: usize = 75;
pub const SDR_SHADOW_DIST0: usize = 76;
pub const SDR_SHADOW_INV: usize = 77;
pub const RING_SHADOW_OFFSET: usize = 78;
pub const RING_SHADOW_STROKE_WIDTH: usize = 80;
pub const RING_SHADOW_RADIUS: usize = 81;
pub const RING_SHADOW_OPACITY: usize = 82;
pub const RING_SHADOW_MASK: usize = 83;
pub const KEY_FILL_HIGHLIGHT_DIR: usize = 84;
pub const KEY_FILL_HIGHLIGHT_HEIGHT: usize = 86;
pub const KEY_FILL_HIGHLIGHT_SPREAD: usize = 87;
pub const KEY_FILL_HIGHLIGHT_AMOUNT: usize = 88;
pub const KEY_FILL_HIGHLIGHT_EFFECT_OFFSET: usize = 89;
pub const KEY_FILL_HIGHLIGHT_COLOR_BIAS: usize = 90;
pub const BLUR_FILL_BLUR_RADIUS: usize = 91;
pub const BLUR_FILL_LIGHTEN_OPACITY: usize = 92;
pub const BLUR_FILL_DARKEN_OPACITY: usize = 93;
pub const BLUR_FILL_NORMAL_OPACITY: usize = 94;
pub const ABERRATION_AMOUNT: usize = 95;
pub const ABERRATION_DIR: usize = 96;
pub const INV_ABERRATION_HEIGHT: usize = 98;
pub const ABERRATION_OFFSET: usize = 99;
pub const SDR_WHITE_VALUE: usize = 100;
pub const CLAMP_LIMIT: usize = 101;
pub const FACE_COLOR_MATRIX_MAX_LUMA_COMPLEMENT: usize = 102;
pub const PRESERVE_HUE: usize = 103;
pub const BLUR_FILL_ENABLED: usize = 104;
pub const STROKE_MODE: usize = 105;
pub const HIGHLIGHT_EXTENSION: usize = 106;
pub const WANTS_HIGHLIGHT_BIAS_CORRECTION: usize = 107;
pub const SDF_ARG: usize = 108;
pub const SDF_TR: usize = 112;
pub const SDF_ARG2: usize = 116;
pub const FLAG_C: usize = 120;
pub const FLAG_R: usize = 121;
pub const FLAG_E: usize = 122;
pub const EDR_SCALE: usize = 123;
pub const SHAPE_CENTER: usize = 124;
pub const CAPTURE_ORIGIN: usize = 126;
pub const POINTS_TO_TEXELS: usize = 128;
pub const DEVICE_SCALE: usize = 129;
pub const ELEMENT_COUNT: usize = 130;
pub const SMOOTHNESS: usize = 131;
pub const CANVAS_SIZE: usize = 132;
pub const ORIGIN_PX: usize = 134;
pub const ELEMENTS: usize = 136;
pub const ELEMENT_STRIDE: usize = 12;
pub const MAX_ELEMENTS: usize = 16;
pub const SHAPE_XFORM: usize = ELEMENTS + ELEMENT_STRIDE * MAX_ELEMENTS;
pub const BACKDROP_CLARITY: usize = SHAPE_XFORM + 4;
pub const COUNT: usize = BACKDROP_CLARITY + 1;

pub const FIELDS: [(&str, usize); 80] = [
    ("displacement_mat", DISPLACEMENT_MAT),
    ("inner_refraction_amount", INNER_REFRACTION_AMOUNT),
    ("inner_refraction_inv_height", INNER_REFRACTION_INV_HEIGHT),
    ("outer_refraction_amount", OUTER_REFRACTION_AMOUNT),
    ("outer_refraction_inv_height", OUTER_REFRACTION_INV_HEIGHT),
    ("refraction_threshold0", REFRACTION_THRESHOLD0),
    ("refraction_threshold1", REFRACTION_THRESHOLD1),
    ("blur_radius", BLUR_RADIUS),
    ("edge_bleed_blur_radius", EDGE_BLEED_BLUR_RADIUS),
    ("edge_bleed_amount", EDGE_BLEED_AMOUNT),
    ("edge_bleed_inv_height", EDGE_BLEED_INV_HEIGHT),
    ("shadow_amount", SHADOW_AMOUNT),
    ("shadow_inv_height", SHADOW_INV_HEIGHT),
    ("shadow_offset", SHADOW_OFFSET),
    ("shadow_blur_radius", SHADOW_BLUR_RADIUS),
    ("shadow_inv_radius", SHADOW_INV_RADIUS),
    ("face_cm0", FACE_CM0),
    ("bleed_cm0", BLEED_CM0),
    ("shadow_cm0", SHADOW_CM0),
    ("shadow_contribution", SHADOW_CONTRIBUTION),
    ("shadow_face_opacity", SHADOW_FACE_OPACITY),
    ("blur_alpha0", BLUR_ALPHA0),
    ("blur_dist0", BLUR_DIST0),
    ("edge_bleed_dist0", EDGE_BLEED_DIST0),
    ("edge_bleed_dist1", EDGE_BLEED_DIST1),
    ("edge_bleed_opacity", EDGE_BLEED_OPACITY),
    ("face_opacity", FACE_OPACITY),
    ("bleed_darken", BLEED_DARKEN),
    ("shadow_dist_offset", SHADOW_DIST_OFFSET),
    ("shadow_opacity", SHADOW_OPACITY),
    ("refraction_opacity", REFRACTION_OPACITY),
    ("holding_tone_opacity", HOLDING_TONE_OPACITY),
    ("sdr_shadow_dist0", SDR_SHADOW_DIST0),
    ("sdr_shadow_inv", SDR_SHADOW_INV),
    ("ring_shadow_offset", RING_SHADOW_OFFSET),
    ("ring_shadow_stroke_width", RING_SHADOW_STROKE_WIDTH),
    ("ring_shadow_radius", RING_SHADOW_RADIUS),
    ("ring_shadow_opacity", RING_SHADOW_OPACITY),
    ("ring_shadow_mask", RING_SHADOW_MASK),
    ("key_fill_highlight_dir", KEY_FILL_HIGHLIGHT_DIR),
    ("key_fill_highlight_height", KEY_FILL_HIGHLIGHT_HEIGHT),
    ("key_fill_highlight_spread", KEY_FILL_HIGHLIGHT_SPREAD),
    ("key_fill_highlight_amount", KEY_FILL_HIGHLIGHT_AMOUNT),
    (
        "key_fill_highlight_effect_offset",
        KEY_FILL_HIGHLIGHT_EFFECT_OFFSET,
    ),
    (
        "key_fill_highlight_color_bias",
        KEY_FILL_HIGHLIGHT_COLOR_BIAS,
    ),
    ("blur_fill_blur_radius", BLUR_FILL_BLUR_RADIUS),
    ("blur_fill_lighten_opacity", BLUR_FILL_LIGHTEN_OPACITY),
    ("blur_fill_darken_opacity", BLUR_FILL_DARKEN_OPACITY),
    ("blur_fill_normal_opacity", BLUR_FILL_NORMAL_OPACITY),
    ("aberration_amount", ABERRATION_AMOUNT),
    ("aberration_dir", ABERRATION_DIR),
    ("inv_aberration_height", INV_ABERRATION_HEIGHT),
    ("aberration_offset", ABERRATION_OFFSET),
    ("sdr_white_value", SDR_WHITE_VALUE),
    ("clamp_limit", CLAMP_LIMIT),
    (
        "face_color_matrix_max_luma_complement",
        FACE_COLOR_MATRIX_MAX_LUMA_COMPLEMENT,
    ),
    ("preserve_hue", PRESERVE_HUE),
    ("blur_fill_enabled", BLUR_FILL_ENABLED),
    ("stroke_mode", STROKE_MODE),
    ("highlight_extension", HIGHLIGHT_EXTENSION),
    (
        "wants_highlight_bias_correction",
        WANTS_HIGHLIGHT_BIAS_CORRECTION,
    ),
    ("sdf_arg", SDF_ARG),
    ("sdf_tr", SDF_TR),
    ("sdf_arg2", SDF_ARG2),
    ("flag_c", FLAG_C),
    ("flag_r", FLAG_R),
    ("flag_e", FLAG_E),
    ("edr_scale", EDR_SCALE),
    ("shape_center", SHAPE_CENTER),
    ("capture_origin", CAPTURE_ORIGIN),
    ("points_to_texels", POINTS_TO_TEXELS),
    ("device_scale", DEVICE_SCALE),
    ("element_count", ELEMENT_COUNT),
    ("smoothness", SMOOTHNESS),
    ("canvas_size", CANVAS_SIZE),
    ("origin_px", ORIGIN_PX),
    ("elements", ELEMENTS),
    ("element_stride", ELEMENT_STRIDE),
    ("shape_xform", SHAPE_XFORM),
    ("backdrop_clarity", BACKDROP_CLARITY),
];
