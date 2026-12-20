use super::{Bounds, Screen, themes::Recognition};
use anyhow::{Context, Result, ensure};
use ort::{session::Session, value::Tensor};

pub(super) struct Model {
    session: Session,
    size: usize,
    classes: Vec<u8>,
    mean: Vec<f32>,
    std: Vec<f32>,
}

impl Model {
    pub(super) fn new() -> Result<Self> {
        ort::init_from(crate::bundle::runtime()?)?.commit();
        let session = Session::builder()?
            .with_intra_threads(std::thread::available_parallelism().map_or(1, |n| n.get().min(4)))
            .map_err(|e| anyhow::anyhow!(e.to_string()))?
            .with_inter_threads(1)
            .map_err(|e| anyhow::anyhow!(e.to_string()))?
            .commit_from_memory(include_bytes!(
                "../../assets/models/chess_piece_classifier.onnx"
            ))?;
        let metadata = session.metadata()?;
        let field = |key| metadata.custom(key).context("Missing classifier metadata");
        let size = field("image_size")?.parse()?;
        let values = |key| -> Result<Vec<f32>> {
            Ok(field(key)?
                .split(',')
                .map(str::parse)
                .collect::<Result<_, _>>()?)
        };
        let (mean, std) = (values("mean")?, values("std")?);
        let classes = field("classes")?
            .split(',')
            .map(|name| match name.as_bytes() {
                [b'w', piece] => piece.to_ascii_uppercase(),
                [b'b', piece] => piece.to_ascii_lowercase(),
                _ => b'.',
            })
            .collect::<Vec<_>>();
        ensure!(
            classes.len() == 13 && mean.len() == 3 && std.len() == 3,
            "Invalid classifier metadata"
        );
        drop(metadata);
        Ok(Self {
            session,
            size,
            classes,
            mean,
            std,
        })
    }
    pub(super) fn classify(
        &mut self,
        img: Screen<'_>,
        b: Bounds,
        out: &mut Recognition,
    ) -> Result<()> {
        let n = self.size;
        let mut tensor = vec![0f32; 64 * 3 * n * n];
        for s in 0..64 {
            let tile = b.tile(s);
            let mut pixels = Vec::with_capacity(tile.w * tile.h * 4);
            for row in img.rows(tile) {
                pixels.extend_from_slice(row.as_flattened());
            }
            let image = image::RgbaImage::from_raw(tile.w as _, tile.h as _, pixels).unwrap();
            let resized = image::imageops::resize(
                &image,
                n as _,
                n as _,
                image::imageops::FilterType::CatmullRom,
            );
            for (i, p) in resized.pixels().enumerate() {
                for c in 0..3 {
                    tensor[(s * 3 + c) * n * n + i] =
                        (p[2 - c] as f32 / 255. - self.mean[c]) / self.std[c];
                }
            }
        }
        let input = Tensor::from_array(([64, 3, n, n], tensor))?;
        let outputs = self.session.run(ort::inputs![input])?;
        let (_, logits) = outputs[0].try_extract_tensor::<f32>()?;
        ensure!(
            logits.len() == 64 * self.classes.len(),
            "Unexpected classifier output"
        );
        out.minimum = 1.;
        out.mean = 0.;
        out.theme = "ONNX".into();
        for (i, scores) in logits.chunks_exact(self.classes.len()).enumerate() {
            let (best, &peak) = scores
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap();
            let quality = 1. / scores.iter().map(|s| (s - peak).exp()).sum::<f32>();
            out.raw.0[i] = self.classes[best];
            out.minimum = out.minimum.min(quality);
            out.mean += quality / 64.;
        }
        Ok(())
    }
}
