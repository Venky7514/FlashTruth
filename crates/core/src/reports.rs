use crate::{hardware::Hardware, *};
use std::{
    io::{Read, Write},
    path::Path,
};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Outcome {
    pub test: Test,
    pub status: String,
    pub message: String,
    #[serde(default)]
    pub config: Option<Config>,
    #[serde(default)]
    pub wall_seconds: f64,
    #[serde(default)]
    pub error_count: u64,
    #[serde(default)]
    pub partial_samples: Vec<Sample>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub schema: u32,
    pub application_version: String,
    pub unix_time: u64,
    pub hardware: Hardware,
    pub results: Vec<BenchmarkResult>,
    #[serde(default)]
    pub outcomes: Vec<Outcome>,
}
impl Report {
    pub fn new(hardware: Hardware) -> Self {
        Self {
            schema: 1,
            application_version: env!("CARGO_PKG_VERSION").into(),
            unix_time: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            hardware,
            results: vec![],
            outcomes: vec![],
        }
    }
    pub fn read(path: &Path) -> Result<Self> {
        if std::fs::metadata(path)?.len() > 64 * MIB {
            return Err(Error::Invalid("report exceeds 64 MiB".into()));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(64 * MIB + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > 64 * MIB {
            return Err(Error::Invalid("report exceeds 64 MiB".into()));
        }
        let r: Self = serde_json::from_slice(&bytes)?;
        if r.schema != 1 {
            return Err(Error::Invalid("unsupported report schema".into()));
        }
        for result in &r.results {
            result.config.validate()?;
            validate_samples(&result.samples)?;
            if !result.duration_s.is_finite()
                || result.duration_s < 0.
                || result.phases.iter().any(|p| {
                    p.sample_start > result.samples.len() || !p.wall_s.is_finite() || p.wall_s < 0.
                })
                || result
                    .summary
                    .drop_index
                    .is_some_and(|i| i >= result.samples.len())
                || result
                    .summary
                    .outlier_indices
                    .iter()
                    .any(|&i| i >= result.samples.len())
            {
                return Err(Error::Invalid(
                    "invalid report phase, duration or sample reference".into(),
                ));
            }
        }
        for outcome in &r.outcomes {
            if let Some(config) = &outcome.config {
                config.validate()?;
            }
            validate_samples(&outcome.partial_samples)?;
            if !outcome.wall_seconds.is_finite() || outcome.wall_seconds < 0. {
                return Err(Error::Invalid("invalid outcome duration".into()));
            }
        }
        Ok(r)
    }
}
fn validate_samples(samples: &[Sample]) -> Result<()> {
    if samples.windows(2).any(|w| w[1].elapsed_s <= w[0].elapsed_s) {
        return Err(Error::Invalid("report timestamps must increase".into()));
    }
    if samples.iter().any(|s| {
        !s.value.is_finite()
            || s.value < 0.
            || !s.elapsed_s.is_finite()
            || s.elapsed_s < 0.
            || s.write_bytes.is_some_and(|n| n > s.bytes)
            || s.latency_us.is_some_and(|v| !v.is_finite() || v < 0.)
            || s.temperature_c.is_some_and(|v| !v.is_finite())
    }) {
        return Err(Error::Invalid("non-finite or negative measurements".into()));
    }
    Ok(())
}
#[derive(Debug, Clone)]
pub struct Comparison {
    pub test: Test,
    pub compatible: bool,
    pub absolute: f64,
    pub percent: Option<f64>,
}
pub fn compatible(x: &BenchmarkResult, y: &BenchmarkResult) -> bool {
    x.test == y.test
        && !x.incomplete_mix()
        && !y.incomplete_mix()
        && x.version == y.version
        && x.config == y.config
        && x.unit == y.unit
        && x.implementation == y.implementation
        && x.lower_is_better == y.lower_is_better
}
pub fn compare(a: &Report, b: &Report) -> Vec<Comparison> {
    a.results
        .iter()
        .filter(|x| !x.incomplete_mix())
        .filter_map(|x| {
            b.results
                .iter()
                .find(|y| compatible(x, y))
                .or_else(|| {
                    b.results
                        .iter()
                        .find(|y| y.test == x.test && !y.incomplete_mix())
                })
                .map(|y| Comparison {
                    test: x.test,
                    compatible: compatible(x, y),
                    absolute: y.summary.mean - x.summary.mean,
                    percent: if x.summary.mean != 0. {
                        Some((y.summary.mean / x.summary.mean - 1.) * 100.)
                    } else {
                        None
                    },
                })
        })
        .collect()
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn csv_cell(value: &str) -> String {
    let prefix = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", value.replace('"', "\"\""))
}
pub fn sanitized(r: &Report) -> Report {
    let mut r = r.clone();
    for v in &mut r.hardware.volumes {
        v.label = "Storage volume".into();
        v.mount.clear();
    }
    r
}
pub fn export(r: &Report, path: &Path) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("json");
    let temporary = tempfile::Builder::new()
        .prefix(".flashtruth-export-")
        .suffix(&format!(".{extension}"))
        .tempfile_in(parent)?;
    export_content(r, temporary.path())?;
    if extension == "json" && temporary.as_file().metadata()?.len() > 64 * MIB {
        return Err(Error::Invalid(
            "JSON report exceeds the 64 MiB import limit; save a smaller session or use CSV/HTML"
                .into(),
        ));
    }
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|e| Error::Io(e.error))?;
    Ok(())
}
fn export_content(r: &Report, path: &Path) -> Result<()> {
    let r = sanitized(r);
    match path.extension().and_then(|s| s.to_str()).unwrap_or("json") {
        "json" => serde_json::to_writer_pretty(std::fs::File::create(path)?, &r)?,
        "csv" => {
            let mut f = std::fs::File::create(path)?;
            writeln!(
                f,
                "test,elapsed_s,value,unit,bytes,write_bytes,operations,latency_us,temperature_c,clock_mhz"
            )?;
            for b in &r.results {
                for s in &b.samples {
                    writeln!(
                        f,
                        "{},{},{},{},{},{},{},{},{},{}",
                        csv_cell(b.test.name()),
                        s.elapsed_s,
                        s.value,
                        csv_cell(&b.unit),
                        s.bytes,
                        s.write_bytes.map(|n| n.to_string()).unwrap_or_default(),
                        s.operations,
                        s.latency_us.map(|v| v.to_string()).unwrap_or_default(),
                        s.temperature_c.map(|v| v.to_string()).unwrap_or_default(),
                        s.clock_mhz.map(|v| v.to_string()).unwrap_or_default()
                    )?;
                }
            }
        }
        "html" => {
            let mut html = String::from(
                "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>FlashTruth report</title><style>body{background:#1c1a2b;color:#efeaff;font:16px system-ui;max-width:1100px;margin:40px auto;padding:24px}section{background:#27253a;padding:24px;margin:20px 0;border-radius:16px;border:1px solid #403c56}h1,h2{color:#cba6f7}td,th{text-align:left;padding:8px}summary{cursor:pointer;color:#91c5ff;padding:8px 0}pre{overflow:auto}svg{width:100%;height:auto;background:#151422;border-radius:10px}strong{color:#94e2ca}</style><h1>FlashTruth / session report</h1><p>Compare the same test with matching settings. Start and end use the first and last fifth of readings, with at least one reading each.</p>",
            );
            html.push_str(&format!(
                "<p>{} · {}</p>",
                escape(&r.hardware.cpu),
                escape(r.hardware.os.as_deref().unwrap_or("Unavailable"))
            ));
            for b in &r.results {
                html.push_str(&format!(
                    r##"<section><h2>{}</h2><p>{}</p><strong>{}</strong><p>{}</p><p>Start {:.3} {} · End {:.3} {} · {:.2} seconds</p><svg viewBox="0 0 1000 200" role="img" aria-label="Performance over elapsed time"><polyline fill="none" stroke="#94e2ca" stroke-width="3" stroke-linecap="round" points=""##,
                    escape(b.test.name()), escape(b.test.purpose()), b.direction(), escape(&b.takeaway()),
                    b.summary.initial, escape(&b.unit), b.summary.sustained, escape(&b.unit), b.duration_s
                ));
                let max = b.summary.max.max(1e-9);
                for s in &b.samples {
                    html.push_str(&format!(
                        "{},{} ",
                        s.elapsed_s / b.duration_s.max(1e-9) * 1000.,
                        195. - s.value / max * 185.
                    ));
                }
                html.push_str("\"/>");
                if let [only] = b.samples.as_slice() {
                    html.push_str(&format!(
                        r##"<circle cx="{}" cy="{}" r="6" fill="#94e2ca"/>"##,
                        only.elapsed_s / b.duration_s.max(1e-9) * 1000.,
                        195. - only.value / max * 185.
                    ));
                }
                html.push_str(&format!("</svg><p>Time from 0 to {:.2} seconds · Scale from 0 to {:.3} {}</p><details><summary>How it works and measurement details</summary><p>{}</p><p>{}</p><p>Mean {:.3} · Median {:.3} · Standard deviation {:.3} · Minimum {:.3} · Maximum {:.3} · Retention {}</p><p>Transferred {} bytes · Reserved writes {} bytes</p><pre>{}</pre></details>",b.duration_s,b.summary.max,escape(&b.unit),escape(b.test.description()),escape(&b.implementation),b.summary.mean,b.summary.median,b.summary.stddev,b.summary.min,b.summary.max,b.summary.retention_percent.map_or("Unavailable".into(),|v|format!("{v:.1}%")),b.bytes,b.host_write_bytes,escape(&serde_json::to_string_pretty(&b.config)?)));
                if let Some(l) = &b.latency {
                    html.push_str(&format!("<p>Latency (us): min {:.2}; mean {:.2}; P50 {:.2}; P95 {:.2}; P99 {:.2}; P99.9 {:.2}; max {:.2}</p>",l.min_us,l.mean_us,l.p50_us,l.p95_us,l.p99_us,l.p999_us,l.max_us));
                }
                html.push_str(&format!("<details><summary>Confidence intervals, correlations and phases</summary><pre>{}</pre><pre>{}</pre><pre>{}</pre></details>",escape(&serde_json::to_string_pretty(&b.analysis)?),escape(&serde_json::to_string_pretty(&b.phases)?),escape(&serde_json::to_string_pretty(&b.metadata)?)));
                for l in &b.limitations {
                    html.push_str(&format!("<p>{}</p>", escape(l)));
                }
                for f in &b.findings {
                    html.push_str(&format!(
                        "<p><b>{}</b> · {} · confidence {}<br>{} {} Action: {}</p>",
                        escape(&f.title),
                        escape(&f.severity),
                        escape(&f.confidence),
                        escape(&f.evidence),
                        escape(&f.explanation),
                        escape(&f.action)
                    ));
                }
                html.push_str("</section>");
            }
            for outcome in &r.outcomes {
                if let Some(f) = diagnostics::outcome(outcome) {
                    html.push_str(&format!("<section><h2>{}</h2><p>{}</p><p>{}</p><p>Confidence: {}</p><p>{}</p></section>",escape(&f.title),escape(&f.evidence),escape(&f.explanation),escape(&f.confidence),escape(&f.action)));
                }
                html.push_str(&format!(
                    "<p>{} / {}: {}</p>",
                    outcome.test.name(),
                    escape(&format!(
                        "{} · {:.1}s · {} error events",
                        outcome.status, outcome.wall_seconds, outcome.error_count
                    )),
                    escape(&outcome.message)
                ));
            }
            html.push_str("</html>");
            std::fs::write(path, html)?;
        }
        "png" => export_png(&r, path)?,
        _ => return Err(Error::Invalid("Use .json, .csv, .html or .png".into())),
    }
    Ok(())
}
fn export_png(r: &Report, path: &Path) -> Result<()> {
    let width = 1200usize;
    if r.results.len() > 128 {
        return Err(Error::Invalid("PNG is limited to 128 curves per image; export a selected benchmark from Results or use JSON/HTML for the entire session".into()));
    }
    let height = 300 * r.results.len().max(1);
    let mut pixels = vec![0u8; width * height * 3];
    for p in pixels.as_chunks_mut::<3>().0 {
        p.copy_from_slice(&[28, 26, 43]);
    }
    for (i, b) in r.results.iter().enumerate() {
        let max = b.summary.max.max(1e-9);
        let mut prev = None;
        for s in &b.samples {
            let x = (40. + s.elapsed_s / b.duration_s.max(1e-9) * 1120.).clamp(0., 1199.) as usize;
            let y = i * 300 + 260 - (s.value / max * 180.).clamp(0., 180.) as usize;
            let offset = (y * width + x) * 3;
            pixels[offset..offset + 3].copy_from_slice(&[148, 226, 202]);
            if let Some((px, py)) = prev {
                let n = x.abs_diff(px).max(y.abs_diff(py)).max(1);
                for j in 0..=n {
                    let xx = px as f64 + (x as f64 - px as f64) * j as f64 / n as f64;
                    let yy = py as f64 + (y as f64 - py as f64) * j as f64 / n as f64;
                    let k = (yy as usize * width + xx as usize) * 3;
                    pixels[k..k + 3].copy_from_slice(&[148, 226, 202]);
                }
            }
            prev = Some((x, y));
        }
    }
    for (i, b) in r.results.iter().enumerate() {
        draw_text(
            &mut pixels,
            width,
            height,
            40,
            i * 300 + 12,
            &format!("FLASHTRUTH / {}", b.test.name()),
            [148, 226, 202],
        );
        draw_text(
            &mut pixels,
            width,
            height,
            40,
            i * 300 + 34,
            &format!(
                "Mean {:.2} {} | retention {} | y: 0 .. {:.2} {}",
                b.summary.mean,
                b.unit,
                b.summary
                    .retention_percent
                    .map_or("N/A".into(), |v| format!("{v:.1}%")),
                b.summary.max,
                b.unit
            ),
            [239, 234, 255],
        );
        draw_text(
            &mut pixels,
            width,
            height,
            40,
            i * 300 + 276,
            &format!(
                "Elapsed time: 0 .. {:.2} seconds | initial/last 20% windows | no overall score",
                b.duration_s
            ),
            [186, 181, 210],
        );
    }
    let mut encoder = png::Encoder::new(std::fs::File::create(path)?, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .add_text_chunk(
            "Description".into(),
            r.results
                .iter()
                .map(|b| {
                    format!(
                        "{}: mean {:.3} {}; x=seconds, y=0..{:.3}",
                        b.test.name(),
                        b.summary.mean,
                        b.unit,
                        b.summary.max
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .map_err(|e| Error::Invalid(e.to_string()))?;
    let mut w = encoder
        .write_header()
        .map_err(|e| Error::Invalid(e.to_string()))?;
    w.write_image_data(&pixels)
        .map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(())
}
fn draw_text(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    x: usize,
    y: usize,
    text: &str,
    color: [u8; 3],
) {
    use font8x8::UnicodeFonts;
    let text = text.replace('µ', "u").replace('·', "/");
    for (i, c) in text.chars().enumerate() {
        if let Some(glyph) = font8x8::BASIC_FONTS.get(c) {
            for (row, bits) in glyph.into_iter().enumerate() {
                for col in 0..8 {
                    let px = x + i * 8 + col;
                    let py = y + row;
                    if bits & (1 << col) != 0 && px < width && py < height {
                        let index = (py * width + px) * 3;
                        pixels[index..index + 3].copy_from_slice(&color);
                    }
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_redacts() {
        let mut r = Report::new(Hardware::default());
        r.hardware.volumes.push(crate::hardware::Volume {
            mount: "/home/private".into(),
            label: "secret".into(),
            ..Default::default()
        });
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("r.json");
        export(&r, &p).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(!text.contains("private"));
        assert!(!text.contains("secret"));
        assert_eq!(Report::read(&p).unwrap().schema, 1);
    }
    #[test]
    fn all_exports_are_readable() {
        let mut r = Report::new(Hardware::default());
        r.results.push(BenchmarkResult::new(
            Test::MemoryRead,
            Config::default(),
            "GB/s",
            false,
            (0..8)
                .map(|i| Sample {
                    elapsed_s: (i + 1) as f64 * 0.25,
                    value: 20. - i as f64,
                    bytes: 1000,
                    operations: 1,
                    write_bytes: None,
                    latency_us: None,
                    temperature_c: None,
                    clock_mhz: None,
                })
                .collect(),
        ));
        let d = tempfile::tempdir().unwrap();
        for ext in ["json", "html", "csv", "png"] {
            let p = d.path().join(format!("report.{ext}"));
            export(&r, &p).unwrap();
            assert!(std::fs::metadata(&p).unwrap().len() > 100);
        }
        let html = std::fs::read_to_string(d.path().join("report.html")).unwrap();
        assert!(html.contains(Test::MemoryRead.purpose()));
        assert!(html.contains("16.50 gigabytes per second"));
        assert!(html.contains("Higher is better"));
        let decoder = png::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(d.path().join("report.png")).unwrap(),
        ));
        let mut reader = decoder.read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut data).unwrap();
        assert_eq!((frame.width, frame.height), (1200, 300));
    }
    #[test]
    fn storage_windows_survive_export_and_legacy_import() {
        let mut report = Report::new(Hardware::default());
        let sample = Sample {
            elapsed_s: 1.,
            value: 1.,
            bytes: 8192,
            write_bytes: Some(4096),
            operations: 2,
            latency_us: Some(20.),
            temperature_c: None,
            clock_mhz: None,
        };
        report.results.push(BenchmarkResult::new(
            Test::MixedIo,
            Config::default(),
            "MB/s",
            false,
            vec![sample],
        ));
        let dir = tempfile::tempdir().unwrap();
        let json = dir.path().join("report.json");
        export(&report, &json).unwrap();
        assert_eq!(
            Report::read(&json).unwrap().results[0].samples[0].write_bytes,
            Some(4096)
        );
        let csv = dir.path().join("report.csv");
        export(&report, &csv).unwrap();
        assert!(
            std::fs::read_to_string(csv)
                .unwrap()
                .contains(",8192,4096,2,")
        );
        report.results[0].samples[0].write_bytes = Some(9000);
        export(&report, &json).unwrap();
        assert!(Report::read(&json).is_err());
        let mut legacy = serde_json::to_value(&report).unwrap();
        legacy["results"][0]["samples"][0]
            .as_object_mut()
            .unwrap()
            .remove("write_bytes");
        std::fs::write(&json, serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(
            Report::read(&json).unwrap().results[0].samples[0].write_bytes,
            None
        );
    }
    #[test]
    fn marker_free_mix_imports_require_both_directions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix.json");
        for (ratio, writes, excluded) in [
            (50, [Some(0), Some(0)], true),
            (50, [Some(4096), Some(4096)], true),
            (50, [Some(0), Some(4096)], false),
            (50, [None, Some(0)], true),
            (50, [None, None], true),
            (0, [Some(4096), Some(4096)], false),
            (100, [Some(0), Some(0)], false),
        ] {
            let samples = writes
                .into_iter()
                .enumerate()
                .map(|(i, write_bytes)| Sample {
                    elapsed_s: (i + 1) as f64,
                    value: 1.,
                    bytes: 4096,
                    operations: 1,
                    write_bytes,
                    latency_us: None,
                    temperature_c: None,
                    clock_mhz: None,
                })
                .collect();
            let mut report = Report::new(Hardware::default());
            let mut r = BenchmarkResult::new(
                Test::MixedIo,
                Config {
                    read_percent: ratio,
                    block_kib: 4,
                    ..Default::default()
                },
                "MB/s",
                false,
                samples,
            );
            r.host_write_bytes = MIB;
            report.results.push(r);
            export(&report, &path).unwrap();
            let imported = Report::read(&path).unwrap();
            let r = &imported.results[0];
            assert_eq!(r.incomplete_mix(), excluded);
            assert_eq!(compatible(r, r), !excluded);
            assert_eq!(compare(&imported, &imported).is_empty(), excluded);
            if writes.contains(&None) {
                assert!(r.mix_warning().unwrap().contains("verified"));
            }
            if ratio == 50 && !excluded {
                let mut inconsistent = r.clone();
                inconsistent
                    .metadata
                    .insert("Read bytes".into(), "8192".into());
                assert!(!compatible(r, &inconsistent));
            }
        }
    }
    #[test]
    fn failed_export_preserves_existing_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("saved.unsupported");
        std::fs::write(&p, "existing report").unwrap();
        assert!(export(&Report::new(Hardware::default()), &p).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "existing report");
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }
    #[test]
    fn csv_escaping() {
        assert_eq!(csv_cell("=1+1"), "\"'=1+1\"");
        assert_eq!(csv_cell("a\"b"), "\"a\"\"b\"");
    }
    #[test]
    fn escaping() {
        assert_eq!(escape("<script>&"), "&lt;script&gt;&amp;");
    }
    #[test]
    fn comparison() {
        let mut a = Report::new(Hardware::default());
        let mut r = BenchmarkResult::new(
            Test::IntegerSingle,
            Config::default(),
            "ops/s",
            false,
            vec![],
        );
        r.summary.mean = 10.;
        a.results.push(r);
        let mut b = a.clone();
        b.results[0].summary.mean = 15.;
        let c = compare(&a, &b);
        assert!(c[0].compatible);
        assert_eq!(c[0].percent, Some(50.));
        b.results[0].config.seed += 1;
        assert!(!compare(&a, &b)[0].compatible);
    }
    #[test]
    fn incomplete_mixes_are_excluded_on_either_side() {
        let mut a = Report::new(Hardware::default());
        let mut r = BenchmarkResult::new(Test::MixedIo, Config::default(), "MB/s", false, vec![]);
        r.metadata.insert("Read operations".into(), "12".into());
        r.metadata.insert("Write operations".into(), "4".into());
        a.results.push(r.clone());
        let mut b = a.clone();
        b.results[0]
            .metadata
            .insert("Read operations".into(), "0".into());
        assert!(!compatible(&a.results[0], &b.results[0]));
        assert!(compare(&a, &b).is_empty());
        assert!(compare(&b, &a).is_empty());
        b.results.push(r.clone());
        assert!(compare(&a, &b)[0].compatible);
        r.limitations
            .push("Incomplete mix. Only one direction completed.".into());
        assert!(r.incomplete_mix());
        r.config.read_percent = 100;
        assert!(!r.incomplete_mix());
    }

    #[test]
    fn comparison_prefers_fully_compatible_candidate() {
        let mut a = Report::new(Hardware::default());
        let mut r = BenchmarkResult::new(Test::Json, Config::default(), "MB/s", false, vec![]);
        r.summary.mean = 10.;
        r.implementation = "current".into();
        a.results.push(r);
        let mut b = a.clone();
        b.results[0].implementation = "older".into();
        let mut compatible = a.results[0].clone();
        compatible.summary.mean = 20.;
        b.results.push(compatible);
        let c = compare(&a, &b);
        assert!(c[0].compatible);
        assert_eq!(c[0].absolute, 10.);
        b.results[1].lower_is_better = true;
        assert!(!compare(&a, &b)[0].compatible);
    }
    #[test]
    fn rejects_negative_samples_and_invalid_references() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("r.json");
        let mut report = Report::new(Hardware::default());
        report.results.push(BenchmarkResult::new(
            Test::Json,
            Config::default(),
            "MB/s",
            false,
            vec![Sample {
                elapsed_s: 1.,
                value: 1.,
                bytes: 1,
                operations: 1,
                write_bytes: None,
                latency_us: None,
                temperature_c: None,
                clock_mhz: None,
            }],
        ));
        for case in 0..4 {
            let mut r = report.clone();
            match case {
                0 => r.results[0].samples[0].value = -1.,
                1 => r.results[0].summary.drop_index = Some(1),
                2 => r.results[0].phases.push(PhaseAnnotation {
                    sample_start: 2,
                    ..Default::default()
                }),
                _ => {
                    let duplicate = r.results[0].samples[0].clone();
                    r.results[0].samples.push(duplicate);
                }
            };
            serde_json::to_writer(std::fs::File::create(&path).unwrap(), &r).unwrap();
            assert!(Report::read(&path).is_err());
        }
    }
}
