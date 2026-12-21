//! Shared wording for the test picker, saved results and offline reports.
use crate::{BenchmarkResult, Test};

impl Test {
    pub fn purpose(self) -> &'static str {
        match self {
            Self::SequentialRead => {
                "How fast can the drive read a large file from start to finish?"
            }
            Self::SequentialWrite => "How fast can the drive save a large file?",
            Self::RandomRead => "How fast can the drive fetch scattered pieces of a file?",
            Self::RandomWrite => "How fast can the drive update scattered pieces of a file?",
            Self::MixedIo => {
                "How much data can the drive handle while reading and writing together?"
            }
            Self::SustainedWrite => "Does write speed hold up during a long transfer?",
            Self::SyncLatency => {
                "How long does a write take when the app waits for the system to confirm the save?"
            }
            Self::CacheRecovery => "Does write speed recover after a pause?",
            Self::IoInterference => {
                "How does running reads and writes together affect drive speed?"
            }
            Self::IntegerSingle => {
                "How fast can one CPU thread work through a chain of whole-number calculations?"
            }
            Self::IntegerMulti => {
                "How fast can the selected CPU threads do whole-number calculations together?"
            }
            Self::Float => "How quickly can the CPU calculate with high-precision decimal values?",
            Self::Simd => {
                "How fast can the CPU multiply matching pairs of numbers and add up the products?"
            }
            Self::Matrix => "How quickly can the CPU multiply grids of numbers?",
            Self::Sort => "How many numbers can the CPU put in order each second?",
            Self::Compression => "How quickly can the CPU compress data already in memory?",
            Self::Decompression => "How quickly can the CPU unpack compressed data in memory?",
            Self::Crypto => {
                "How fast can the CPU calculate a SHA-256 checksum to check data for changes?"
            }
            Self::Branch => {
                "How quickly can the CPU process a series of decisions that depend on the input?"
            }
            Self::Cache => "How fast can the CPU revisit data in a fixed area of memory?",
            Self::MemoryRead => "How quickly can the CPU read data from memory or its cache?",
            Self::MemoryWrite => "How quickly can the CPU fill a block of memory?",
            Self::MemoryCopy => "How quickly can the CPU copy data between two areas of memory?",
            Self::PointerChase => {
                "How long does one memory lookup take when each lookup depends on the previous one?"
            }
            Self::Allocation => "How often can the app reserve and release memory?",
            Self::MemoryIntegrity => {
                "How quickly can the app write and check patterns in the selected portion of RAM?"
            }
            Self::GpuCompute => {
                "How fast can the graphics processor perform 32-bit calculations in parallel?"
            }
            Self::GpuFp16 => {
                "How fast can the graphics processor perform lower-precision 16-bit calculations?"
            }
            Self::GpuMatrix => "How quickly can the graphics processor multiply grids of numbers?",
            Self::GpuUpload => {
                "How fast can data move from system memory to the graphics processor?"
            }
            Self::GpuDownload => {
                "How fast can data move from the graphics processor back to system memory?"
            }
            Self::GpuBandwidth => {
                "How much data can the graphics processor read and write in its own buffers?"
            }
            Self::GpuReduction => {
                "How quickly can the graphics processor add up groups of numbers in parallel?"
            }
            Self::GpuGraphics => {
                "How many frames of this 3D scene can the graphics processor draw each second?"
            }
            Self::VramIntegrity => {
                "How fast can the app check patterns in the selected graphics memory allocation?"
            }
            Self::Json => "How fast can the app read and interpret structured JSON records?",
            Self::Text => "How quickly can the app scan text and count matching words?",
            Self::ImageResize => "How many pictures can the app resize each second?",
            Self::ImageCodec => "How many pictures can the app save as PNG and decode each second?",
            Self::Database => {
                "How many summary queries can a database in memory answer each second?"
            }
            Self::FileCompress => "How quickly can the app compress a file into an archive?",
            Self::FileExtract => "How quickly can the app unpack an archive to disk?",
            Self::FileCopy => "How quickly can the app copy a file in the selected folder?",
            Self::SmallFiles => "How many small files can the app create each second?",
            Self::VideoEncode => {
                "How quickly can FFmpeg encode generated video frames without losing detail?"
            }
            Self::CodeCompile => {
                "How quickly can the Rust compiler process a small generated program?"
            }
            Self::Productivity => {
                "How often can the app finish a round of data, image, text and database tasks?"
            }
        }
    }
}

pub fn quantity(value: f64, unit: &str) -> String {
    let words = match unit {
        "iterations/s" => "iterations per second",
        "elements/s" => "numbers sorted per second",
        "MB/s" => "megabytes per second",
        "GB/s" => "gigabytes per second",
        "verified GB/s" => "gigabytes checked per second",
        "ns/access" => "nanoseconds per lookup",
        "µs" => "microseconds per write and sync",
        "GFLOPS" => return format!("{value:.3} billion floating-point operations per second"),
        "FPS" => "frames per second in this scene",
        "cycles/s" => "rounds per second",
        _ => return format!("{} {}", decimal(value), unit.replace("/s", " per second")),
    };
    format!("{} {words}", decimal(value))
}

fn decimal(n: f64) -> String {
    if n.abs() >= 1e9 {
        format!("{:.2} billion", n / 1e9)
    } else if n.abs() >= 1e6 {
        format!("{:.2} million", n / 1e6)
    } else if n.abs() >= 1e4 {
        format!("{:.2} thousand", n / 1e3)
    } else if n != 0. && n.abs() < 0.01 {
        format!("{n:.6}")
    } else {
        format!("{n:.2}")
    }
}

impl BenchmarkResult {
    pub fn direction(&self) -> &'static str {
        if self.lower_is_better {
            "Lower is better"
        } else {
            "Higher is better"
        }
    }

    pub fn takeaway(&self) -> String {
        let s = &self.summary;
        if s.count == 0 {
            return "No samples were recorded.".into();
        }
        let average = quantity(s.mean, &self.unit);
        let detail = match self.test {
            Test::CacheRecovery => "Compare the write phases before and after the pause.".into(),
            Test::IoInterference => {
                "The workload changes by design. Compare the separate read, write and mixed phases."
                    .into()
            }
            _ if s.count < 6 || s.initial <= 0. => {
                "Too few comparable readings to judge a trend.".into()
            }
            _ => {
                let change = (s.sustained / s.initial - 1.) * 100.;
                let metric = if self.lower_is_better {
                    "Wait time"
                } else {
                    "Speed"
                };
                if change.abs() < 0.05 {
                    format!("{metric} changed by less than 0.05% from start to finish.")
                } else {
                    let verb = if change > 0. { "rose" } else { "fell" };
                    format!(
                        "{metric} {verb} by {:.1}% from start to finish.",
                        change.abs()
                    )
                }
            }
        };
        format!("This test averaged {average}. {detail}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, statistics};
    #[test]
    fn every_picker_entry_has_a_question_and_readable_unit() {
        for test in Test::ALL {
            assert!(test.purpose().ends_with('?'));
            assert!(!quantity(1., test.unit()).contains('/'));
        }
    }
    #[test]
    fn trends_use_actual_wait_time_and_avoid_phase_and_short_run_claims() {
        let mut r = BenchmarkResult::new(
            Test::PointerChase,
            Config::default(),
            "ns/access",
            true,
            vec![],
        );
        r.summary = statistics::summarize(&[10., 10., 10., 10., 10., 15.], true);
        assert!(r.takeaway().contains("Wait time rose by 50.0%"));
        r.test = Test::IoInterference;
        assert!(r.takeaway().contains("changes by design"));
        r.test = Test::IntegerSingle;
        r.lower_is_better = false;
        r.summary = statistics::summarize(&[1.], false);
        assert!(r.takeaway().contains("Too few"));
        r.summary = statistics::summarize(&[100., 90., 80., 75., 72., 70.], false);
        assert!(r.takeaway().contains("Speed fell by 30.0%"));
    }
}
