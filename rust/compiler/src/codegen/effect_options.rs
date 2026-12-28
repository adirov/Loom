use super::{Codegen, Scope, lint::edit_distance};
use crate::syntax::{Arg, Location, Modifier};

impl Codegen<'_> {
    pub(super) fn effect_options(&mut self, m: &Modifier, scope: &Scope) {
        if !self.lints {
            return;
        }
        let known: &[&str] = match m.name.as_str() {
            "animation" | "colorAnimation" => &[
                "value",
                "duration",
                "curve",
                "delay",
                "spring",
                "response",
                "bounce",
                "mass",
                "stiffness",
                "damping",
                "springDuration",
                "appear",
            ],
            "glass" | "backdrop" => &[
                "value",
                "material",
                "radius",
                "cornerRadius",
                "tint",
                "tintAlpha",
                "customTint",
                "appearance",
                "interactive",
                "border",
                "shadow",
                "look",
                "style",
                "clip",
                "image",
                "forceBlur",
                "fadesOut",
                "reuse",
                "ancestorPress",
                "contentLensing",
                "outlineBlur",
                "lensDepth",
                "elevation",
                "flatten",
                "clarity",
                "blur",
                "saturation",
                "brightness",
                "blending",
                "followsWindow",
                "edge",
                "edgeSize",
                "fade",
                "displacement",
            ],
            "shadow" => &["color", "radius", "x", "y", "opacity", "path"],
            "rotation3D" => &["value", "angle", "axis", "perspective"],
            "gradient" => &[
                "type",
                "colors",
                "stops",
                "locations",
                "angle",
                "start",
                "end",
                "startAngle",
                "center",
                "space",
                "band",
                "duration",
                "at",
                "within",
                "outside",
                "static",
                "vertical",
                "phase",
                "rotation",
                "pattern",
                "patternSize",
                "intensity",
                "invert",
                "canvas",
                "overlay",
                "samples",
                "sampleAt",
            ],
            "keyframes" => &[
                "opacity",
                "scale",
                "rotation",
                "x",
                "y",
                "width",
                "height",
                "scaleX",
                "scaleY",
                "shadowOpacity",
                "blur",
                "strokeStart",
                "strokeEnd",
                "lineDashPhase",
                "reveal",
                "lineWidth",
                "startAngle",
                "cornerRadius",
                "maskWidth",
                "maskHeight",
                "maskRadius",
                "maskX",
                "maskY",
                "background",
                "foreground",
                "path",
                "gradientColors",
                "gradientStops",
                "text",
                "matrix",
                "maskRect",
                "dashPhase",
                "color",
                "opacityCurve",
                "scaleCurve",
                "rotationCurve",
                "xCurve",
                "yCurve",
                "widthCurve",
                "heightCurve",
                "scaleXCurve",
                "scaleYCurve",
                "shadowOpacityCurve",
                "blurCurve",
                "strokeStartCurve",
                "strokeEndCurve",
                "lineDashPhaseCurve",
                "revealCurve",
                "lineWidthCurve",
                "startAngleCurve",
                "cornerRadiusCurve",
                "maskWidthCurve",
                "maskHeightCurve",
                "maskRadiusCurve",
                "maskXCurve",
                "maskYCurve",
                "backgroundCurve",
                "foregroundCurve",
                "pathCurve",
                "gradientColorsCurve",
                "gradientStopsCurve",
                "textCurve",
                "matrixCurve",
                "maskRectCurve",
                "dashPhaseCurve",
                "colorCurve",
                "maskCurve",
                "params",
                "events",
                "fall",
                "copies",
                "timeline",
                "times",
                "duration",
                "delay",
                "curve",
                "curves",
                "repeat",
                "autoreverse",
                "restart",
                "since",
                "phase",
                "offset",
                "settle",
                "sampled",
                "maskInvert",
            ],
            _ => return,
        };
        self.check_options(&m.args, &format!(".{}", m.name), known, &m.name, m.loc, scope);
    }

    pub(super) fn check_options(
        &mut self,
        args: &[Arg],
        name: &str,
        known: &[&str],
        docs: &str,
        loc: Location,
        scope: &Scope,
    ) {
        if self.lints {
            for arg in args {
                if let Some(label) = arg.label.as_deref() {
                    self.check_option(label, name, known, docs, arg.loc.unwrap_or(loc), scope);
                }
            }
        }
    }

    pub(super) fn check_option(
        &mut self,
        label: &str,
        name: &str,
        known: &[&str],
        docs: &str,
        loc: Location,
        scope: &Scope,
    ) {
        if known.contains(&label) {
            return;
        }
        let count = crate::text::count(label);
        let lower = label.to_lowercase();
        let near = known
            .iter()
            .map(|key| (edit_distance(&lower, &key.to_lowercase()), key))
            .filter(|(d, _)| *d <= 2.max(count / 3) && *d < count)
            .min();
        let help = match near {
            Some((_, key)) => format!("did you mean {key}:?"),
            None => format!("`loomc docs {docs}` lists the options"),
        };
        self.report_input(format!("{name} has no {label}:, so this argument does nothing ({help})"), loc, scope, true);
    }
}
