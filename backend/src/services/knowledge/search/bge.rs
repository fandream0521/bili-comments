//! CPU inference for one pinned BGE-small-zh-v1.5 checkpoint. Never loads executable model code.
use anyhow::{Context, Result, ensure};
use ndarray::{Array1, Array2, s};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs::File, io::Read, path::Path};

const SIZE: usize = 512;
type Matrix = Array2<f32>;
pub(super) type Vector = Array1<f32>;

fn checked(path: &Path, len: usize, hash: &str) -> Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(len);
    File::open(path)
        .with_context(|| {
            format!(
                "缺少本机模型 {}，请按 README 安装或改用混合检索",
                path.display()
            )
        })?
        .take(len as u64 + 1)
        .read_to_end(&mut buf)?;
    ensure!(
        buf.len() == len && format!("{:x}", Sha256::digest(&buf)) == hash,
        "本机 BGE 模型校验失败，请重新安装"
    );
    Ok(buf)
}

struct Weights(HashMap<String, Matrix>);
impl Weights {
    fn load(dir: &Path) -> Result<Self> {
        // Only the file with this exact digest is accepted, including the tensor metadata.
        let bytes = checked(
            &dir.join("model.safetensors"),
            95_827_648,
            "354763b9b1357bc9c44f62c6be2276321081ed2567773608c0d0785b61d5a026",
        )?;
        let base = 8 + u64::from_le_bytes(bytes[..8].try_into()?) as usize;
        let header: HashMap<String, serde_json::Value> = serde_json::from_slice(&bytes[8..base])?;
        let mut tensors = HashMap::new();
        for (key, value) in header {
            if value["dtype"] != "F32" || key.starts_with("pooler.") {
                continue;
            }
            let shape: Vec<usize> = serde_json::from_value(value["shape"].clone())?;
            let [start, end]: [usize; 2] = serde_json::from_value(value["data_offsets"].clone())?;
            let values = bytes[base + start..base + end]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            tensors.insert(
                key,
                Matrix::from_shape_vec((shape[0], shape.get(1).copied().unwrap_or(1)), values)?,
            );
        }
        Ok(Self(tensors))
    }
    fn get(&mut self, name: &str) -> Result<Matrix> {
        self.0
            .remove(name)
            .with_context(|| format!("模型缺少 {name}"))
    }
    fn pair(&mut self, name: &str) -> Result<Pair> {
        Ok(Pair(
            self.get(&format!("{name}.weight"))?,
            self.get(&format!("{name}.bias"))?.column(0).to_owned(),
        ))
    }
}
struct Pair(Matrix, Vector);
impl Pair {
    fn linear(&self, x: &Matrix) -> Matrix {
        x.dot(&self.0.t()) + &self.1
    }
    fn normalize(&self, x: &mut Matrix) {
        for mut row in x.rows_mut() {
            let mean = row.sum() / SIZE as f32;
            row -= mean;
            let inv = (row.dot(&row) / SIZE as f32 + 1e-12).sqrt().recip();
            row *= inv;
            row *= &self.0.column(0);
            row += &self.1;
        }
    }
}
struct Layer {
    q: Pair,
    k: Pair,
    v: Pair,
    project: Pair,
    norm: Pair,
    up: Pair,
    down: Pair,
    output: Pair,
}
impl Layer {
    fn new(weights: &mut Weights, i: usize) -> Result<Self> {
        let mut pair = |name: &str| weights.pair(&format!("encoder.layer.{i}.{name}"));
        Ok(Self {
            q: pair("attention.self.query")?,
            k: pair("attention.self.key")?,
            v: pair("attention.self.value")?,
            project: pair("attention.output.dense")?,
            norm: pair("attention.output.LayerNorm")?,
            up: pair("intermediate.dense")?,
            down: pair("output.dense")?,
            output: pair("output.LayerNorm")?,
        })
    }
    fn forward(&self, x: &mut Matrix) {
        let q = self.q.linear(x);
        let k = self.k.linear(x);
        let v = self.v.linear(x);
        let mut out = Matrix::zeros(x.dim());
        for start in (0..SIZE).step_by(64) {
            let head = s![.., start..start + 64];
            let mut scores = q.slice(head).dot(&k.slice(head).t());
            for mut r in scores.rows_mut() {
                let max = r.fold(f32::NEG_INFINITY, |a, &b| a.max(b));
                r.mapv_inplace(|z| ((z - max) / 8.).exp());
                r /= r.sum();
            }
            out.slice_mut(head).assign(&scores.dot(&v.slice(head)));
        }
        *x += &self.project.linear(&out);
        self.norm.normalize(x);
        let mut h = self.up.linear(x);
        h.mapv_inplace(|a| a * 0.5 * (1. + libm::erff(a * std::f32::consts::FRAC_1_SQRT_2)));
        *x += &self.down.linear(&h);
        self.output.normalize(x);
    }
}

pub(super) struct Encoder {
    vocab: HashMap<String, usize>,
    word: Matrix,
    pos: Matrix,
    norm: Pair,
    layers: Vec<Layer>,
}
impl Encoder {
    pub fn load(dir: &Path) -> Result<Self> {
        let bytes = checked(
            &dir.join("vocab.txt"),
            109_540,
            "45bbac6b341c319adc98a532532882e91a9cefc0329aa57bac9ae761c27b291c",
        )?;
        let vocab = std::str::from_utf8(&bytes)?
            .lines()
            .enumerate()
            .map(|(i, w)| (w.to_owned(), i))
            .collect();
        let mut w = Weights::load(dir)?;
        let pos = w.get("embeddings.position_embeddings.weight")?
            + w.get("embeddings.token_type_embeddings.weight")?.row(0);
        Ok(Self {
            vocab,
            word: w.get("embeddings.word_embeddings.weight")?,
            pos,
            norm: w.pair("embeddings.LayerNorm")?,
            layers: (0..4)
                .map(|i| Layer::new(&mut w, i))
                .collect::<Result<_>>()?,
        })
    }
    fn tokens(&self, text: &str) -> Vec<usize> {
        // Chinese characters and punctuation are individual tokens. Apply greedy WordPiece to ASCII runs.
        let mut ids = vec![101];
        let mut ascii = String::new();
        for c in text.chars().chain([' ']) {
            if c.is_ascii_alphanumeric() {
                ascii.push(c.to_ascii_lowercase());
                continue;
            }
            if !ascii.is_empty() {
                let before = ids.len();
                let mut start = 0;
                while start < ascii.len() {
                    let prefix = if start == 0 { "" } else { "##" };
                    let found = (start + 1..=ascii.len().min(start + 100))
                        .rev()
                        .find_map(|end| {
                            self.vocab
                                .get(&format!("{prefix}{}", &ascii[start..end]))
                                .map(|id| (end, *id))
                        });
                    let Some((end, id)) = found else {
                        ids.truncate(before);
                        ids.push(100);
                        break;
                    };
                    ids.push(id);
                    start = end;
                }
                ascii.clear();
            }
            if !c.is_whitespace() && !c.is_control() {
                ids.push(*self.vocab.get(&c.to_string()).unwrap_or(&100));
            }
            if ids.len() >= 511 {
                break;
            }
        }
        ids.truncate(511);
        ids.push(102);
        ids
    }
    pub fn encode(&self, text: &str) -> Vector {
        let ids = self.tokens(text);
        let mut x = self.word.select(ndarray::Axis(0), &ids);
        x += &self.pos.slice(s![..ids.len(), ..]);
        self.norm.normalize(&mut x);
        for layer in &self.layers {
            layer.forward(&mut x);
        }
        let mut cls = x.row(0).to_owned();
        cls /= cls.dot(&cls).sqrt().max(1e-12);
        cls
    }
}

#[test]
#[ignore = "需安装校验通过的本机 BGE 模型"]
fn bge_reference() -> Result<()> {
    let e = Encoder::load(&crate::services::storage::Storage::local().embedding_model())?;
    assert_eq!(e.tokens("安柏"), [101, 2128, 3377, 102]);
    assert_eq!(e.tokens(&"安".repeat(655)).len(), 512);
    let x = e.encode("安柏送了什么");
    let expected = [
        0.04999235,
        0.02734508,
        0.01205522,
        0.08708894,
        0.0540651,
        -0.03741157,
        -0.04208388,
        0.01556655,
    ];
    for (&a, b) in x.iter().zip(expected) {
        assert!((a - b).abs() < 0.0001, "{a} vs {b}");
    }
    assert!((x.dot(&e.encode("安柏赠送了风之翼")) - 0.7176922).abs() < 0.0001);
    assert!((x.dot(&e.encode("今日天气晴朗")) - 0.18682167).abs() < 0.0001);
    Ok(())
}

#[test]
fn invalid_model_data_is_rejected_before_parsing() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("bge-invalid-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("vocab.txt");
    std::fs::write(&file, vec![0u8; 109540])?;
    let err = Encoder::load(&dir).err().unwrap();
    assert!(err.to_string().contains("校验失败"));
    std::fs::remove_file(file)?;
    std::fs::remove_dir(dir)?;
    Ok(())
}
