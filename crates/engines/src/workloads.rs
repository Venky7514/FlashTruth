use flashtruth_core::*;
use std::{hint::black_box, io::Cursor, time::Instant};
pub fn run(j: &Job, cancel: &Cancellation, emit: &mut dyn FnMut(Event)) -> Result<BenchmarkResult> {
    if matches!(j.test, Test::VideoEncode | Test::CodeCompile) {
        return crate::helpers::run(j, cancel, emit);
    }
    if j.test.uses_files() {
        return files(j, cancel, emit);
    }
    emit(Event::Phase("Preparing offline dataset v1".into()));
    let records: Vec<_> = (0..10_000)
        .map(|i| serde_json::json!({"id":i,"name":format!("record-{i}"),"value":i*7}))
        .collect();
    let json = serde_json::to_vec(&records)?;
    let text = "FlashTruth measures sustained performance with reproducible local workloads.\n"
        .repeat(16_384);
    let image = image::RgbImage::from_fn(1024, 1024, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, ((x ^ y) % 256) as u8])
    });
    let mut connection = rusqlite::Connection::open_in_memory().map_err(db_error)?;
    connection
        .execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, value INTEGER NOT NULL);")
        .map_err(db_error)?;
    {
        let t = connection.transaction().map_err(db_error)?;
        {
            let mut stmt = t
                .prepare("INSERT INTO items VALUES (?1, ?2)")
                .map_err(db_error)?;
            for i in 0..10_000 {
                stmt.execute((i, i * 7)).map_err(db_error)?;
            }
        }
        t.commit().map_err(db_error)?;
    }
    let unit = match j.test {
        Test::ImageResize | Test::ImageCodec => "images/s",
        Test::Database => "queries/s",
        Test::Productivity => "cycles/s",
        _ => "MB/s",
    };
    let mut r = crate::measure(
        || {
            let timer = Instant::now();
            let elapsed;
            let (amount, bytes, valid) = match j.test {
                Test::Json => {
                    let out: Vec<serde_json::Value> = serde_json::from_slice(black_box(&json))?;
                    black_box(&out);
                    elapsed = timer.elapsed().as_secs_f64();
                    (
                        json.len() as f64 / 1e6,
                        json.len() as u64,
                        out.len() == 10_000 && out[9999]["value"] == 69993,
                    )
                }
                Test::Text => {
                    let count = black_box(&text)
                        .split_whitespace()
                        .filter(|word| word.len() > 5)
                        .count();
                    black_box(count);
                    elapsed = timer.elapsed().as_secs_f64();
                    (
                        text.len() as f64 / 1e6,
                        text.len() as u64,
                        count == 6 * 16_384,
                    )
                }
                Test::ImageResize => {
                    let out = image::imageops::resize(
                        black_box(&image),
                        256,
                        256,
                        image::imageops::FilterType::Lanczos3,
                    );
                    black_box(&out);
                    elapsed = timer.elapsed().as_secs_f64();
                    (1., 1024 * 1024 * 3, out.dimensions() == (256, 256))
                }
                Test::ImageCodec => {
                    let mut out = Cursor::new(Vec::new());
                    image
                        .write_to(&mut out, image::ImageFormat::Png)
                        .map_err(|e| Error::Validation(e.to_string()))?;
                    let decoded = image::load_from_memory(out.get_ref())
                        .map_err(|e| Error::Validation(e.to_string()))?
                        .to_rgb8();
                    elapsed = timer.elapsed().as_secs_f64();
                    (1., 1024 * 1024 * 3, decoded == image)
                }
                Test::Database => {
                    let mut sum = 0i64;
                    let mut stmt = connection
                        .prepare_cached("SELECT sum(value) FROM items WHERE id >= ?1 AND id < ?2")
                        .map_err(db_error)?;
                    for i in 0..100 {
                        sum += stmt
                            .query_row((i * 100, (i + 1) * 100), |r| r.get::<_, i64>(0))
                            .map_err(db_error)?;
                    }
                    black_box(sum);
                    elapsed = timer.elapsed().as_secs_f64();
                    (100., 0, sum == 349_965_000)
                }
                Test::Productivity => {
                    let parsed: Vec<serde_json::Value> = serde_json::from_slice(&json)?;
                    let resized = image::imageops::resize(
                        &image,
                        256,
                        256,
                        image::imageops::FilterType::Triangle,
                    );
                    let count = text.split_whitespace().filter(|w| w.len() > 5).count();
                    let sum: i64 = connection
                        .query_row("SELECT sum(value) FROM items", [], |r| r.get(0))
                        .map_err(db_error)?;
                    elapsed = timer.elapsed().as_secs_f64();
                    let valid = parsed.len() == 10_000
                        && parsed[9999]["value"] == 69993
                        && resized.dimensions() == (256, 256)
                        && count == 6 * 16_384
                        && sum == 349_965_000;
                    black_box((&parsed, &resized, count, sum));
                    (
                        1.,
                        (json.len() + text.len() + 1024 * 1024 * 3) as u64,
                        valid,
                    )
                }
                _ => return Err(Error::Unsupported("workload".into())),
            };
            if !valid {
                return Err(Error::Validation(
                    "real world dataset output mismatch".into(),
                ));
            }
            Ok((amount / elapsed, bytes, 1, elapsed))
        },
        j,
        cancel,
        emit,
        unit,
        false,
    )?;
    r.implementation =
        "Deterministic dataset v1; SQLite in memory; image 1024² RGB; JSON 10,000 records".into();
    Ok(r)
}
fn db_error(e: rusqlite::Error) -> Error {
    Error::Validation(e.to_string())
}
fn files(j: &Job, cancel: &Cancellation, emit: &mut dyn FnMut(Event)) -> Result<BenchmarkResult> {
    crate::file_workloads::run(j, cancel, emit)
}
