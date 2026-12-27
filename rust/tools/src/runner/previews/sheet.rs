use super::SheetLayout;
use loom_render::{
    Frame,
    geometry::Affine,
    picture_layer::{CornerClip, PictureLayer},
};

pub(super) fn compose(
    layout: &SheetLayout<'_>,
    pictures: &[PictureLayer],
    labels: &[PictureLayer],
) -> Result<Vec<u8>, String> {
    let count = layout.tiles.len();
    if count == 0 || count > 12 || pictures.len() != count || labels.len() != count {
        return Err("Preview sheet inputs do not match its layout".into());
    }

    let frame = Frame {
        x: 0.,
        y: 0.,
        width: f64::from(layout.width),
        height: f64::from(layout.height),
    };
    let mut sheet = PictureLayer::covering(frame).map_err(|error| format!("{error:?}"))?;
    fill(&mut sheet, frame, [0.14, 0.14, 0.14, 1.])?;

    for (index, label) in labels.iter().enumerate() {
        draw_layer(
            &mut sheet,
            label,
            layout.label(index).ok_or("Invalid preview label frame")?,
        )?;
    }
    for (index, picture) in pictures.iter().enumerate() {
        let frame = layout
            .picture(index)
            .ok_or("Invalid preview picture frame")?;
        draw_layer(&mut sheet, picture, frame)?;
    }

    super::super::shot::encode_picture(&sheet)
        .ok_or_else(|| "Could not encode preview sheet".into())
}

fn fill(sheet: &mut PictureLayer, frame: Frame, color: [f32; 4]) -> Result<(), String> {
    sheet
        .fill_round(
            CornerClip {
                frame,
                radius: 0.,
                corners: [false; 4],
                smooth: false,
            },
            None,
            Affine::IDENTITY,
            color,
        )
        .map_err(|error| format!("{error:?}"))
}

fn draw_layer(sheet: &mut PictureLayer, layer: &PictureLayer, frame: Frame) -> Result<(), String> {
    let image = layer.image().ok_or("Invalid preview layer")?;
    sheet
        .draw_pixels(image, frame, Affine::IDENTITY, false, None, None)
        .map_err(|error| format!("{error:?}"))
}
