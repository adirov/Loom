use super::{input::{integer, number}, row_ways};
use loom_runtime::{display::{HostLayer, HostPicture, Shell}, identity::InstanceId, page::Page, session::Input};

type Frame = loom_runtime::model::Frame;

pub(super) fn read(page: &Page<'_>, layers: &[Input<'_>]) -> Option<Vec<(InstanceId, Vec<HostLayer>)>> {
    let mut ways = Vec::with_capacity(layers.len());
    let mut parts = Vec::with_capacity(layers.len());
    for &layer in layers {
        let Input::List(&[way, Input::List(own)]) = layer else { return None };
        ways.push(way);
        parts.push(own.iter().map(|&part| part_of(part)).collect::<Option<Vec<_>>>()?);
    }
    let views = row_ways::rows(page, &ways)?;
    Some(views.into_iter().zip(parts).filter_map(|(view, parts)| Some((view?, parts))).collect())
}

fn part_of(part: Input<'_>) -> Option<HostLayer> {
    let Input::List(&[picture, leaving, arrival, fill, tint, shape, ground, image, opacity, turn, blend, Input::List(cuts)]) = part else {
        return None;
    };
    Some(HostLayer {
        picture: given(picture, host_picture)?,
        leaving: given(leaving, host_picture)?,
        arrival: share(arrival)?,
        fill: given(fill, ink)?,
        tint: given(tint, ink)?,
        shape: shell(shape)?,
        ground: given(ground, frame)?,
        image: frame(image)?,
        opacity: share(opacity)?,
        turn: finite(turn)?,
        blend: given(blend, |blend| match blend {
            Input::List(&[mode, Input::Bool(linear)]) => Some((integer(mode)?, linear)),
            _ => None,
        })?,
        cuts: cuts.iter().map(|&cut| shell(cut)).collect::<Option<_>>()?,
    })
}

fn given<'a, T>(value: Input<'a>, read: impl FnOnce(Input<'a>) -> Option<T>) -> Option<Option<T>> {
    if matches!(value, Input::Null) { Some(None) } else { read(value).map(Some) }
}

fn host_picture(value: Input<'_>) -> Option<HostPicture> {
    let Input::List(&[handle, stamp]) = value else { return None };
    Some(HostPicture { handle: integer(handle)?, stamp: integer(stamp)? })
}

fn finite(value: Input<'_>) -> Option<f64> {
    number(value).filter(|value| value.is_finite())
}

fn share(value: Input<'_>) -> Option<f64> {
    finite(value).map(|value| value.clamp(0., 1.))
}

fn numbers<const N: usize>(values: &[Input<'_>]) -> Option<[f64; N]> {
    let values = values.iter().map(|&value| finite(value)).collect::<Option<Vec<_>>>()?;
    values.try_into().ok()
}

fn ink(value: Input<'_>) -> Option<[f64; 4]> {
    let Input::List(parts) = value else { return None };
    numbers(parts).map(|ink: [f64; 4]| ink.map(|part| part.clamp(0., 1.)))
}

fn frame(value: Input<'_>) -> Option<Frame> {
    let Input::List(sides) = value else { return None };
    let [x, y, width, height] = numbers(sides)?;
    Some(Frame { x, y, width, height })
}

fn shell(value: Input<'_>) -> Option<Shell> {
    let Input::List(&[place, Input::List(radii), Input::Bool(smooth)]) = value else { return None };
    let radii = radii.iter().map(|&radius| number(radius).map(|radius| if radius.is_finite() { radius } else { 0. })).collect::<Option<Vec<_>>>()?;
    Some(Shell { frame: frame(place)?, radii: radii.try_into().ok()?, smooth })
}
