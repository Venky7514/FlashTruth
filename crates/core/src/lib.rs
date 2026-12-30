pub mod analysis;
pub mod diagnostics;
pub mod guide;
pub mod hardware;
pub mod platform;
pub mod recovery;
pub mod reports;
pub mod statistics;

use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub const MIB: u64 = 1024 * 1024;
pub const BENCHMARK_VERSION: u32 = 4;
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Invalid configuration: {0}")]
    Invalid(String),
    #[error("Cancelled by user")]
    Cancelled,
    #[error("Unsupported: {0}")]
    Unsupported(String),
    #[error("Safety limit: {0}")]
    Safety(String),
    #[error("Validation failed: {0}")]
    Validation(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("GPU: {0}")]
    Gpu(String),
}
pub type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Default)]
pub struct Cancellation(pub Arc<AtomicBool>);
impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn check(&self) -> Result<()> {
        if self.0.load(Ordering::Acquire) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Category {
    Storage,
    Cpu,
    Memory,
    Gpu,
    Workloads,
}
impl Category {
    pub const ALL: [Self; 5] = [
        Self::Storage,
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::Workloads,
    ];
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Test {
    SequentialRead,
    SequentialWrite,
    RandomRead,
    RandomWrite,
    MixedIo,
    SustainedWrite,
    SyncLatency,
    CacheRecovery,
    IoInterference,
    IntegerSingle,
    IntegerMulti,
    Float,
    Simd,
    Matrix,
    Sort,
    Compression,
    Decompression,
    Crypto,
    Branch,
    Cache,
    MemoryRead,
    MemoryWrite,
    MemoryCopy,
    PointerChase,
    Allocation,
    MemoryIntegrity,
    GpuCompute,
    GpuFp16,
    GpuMatrix,
    GpuUpload,
    GpuDownload,
    GpuBandwidth,
    GpuReduction,
    GpuGraphics,
    VramIntegrity,
    Json,
    Text,
    ImageResize,
    ImageCodec,
    Database,
    FileCompress,
    FileExtract,
    FileCopy,
    SmallFiles,
    VideoEncode,
    CodeCompile,
    Productivity,
}
impl Test {
    pub const ALL: [Self; 47] = [
        Self::SequentialRead,
        Self::SequentialWrite,
        Self::RandomRead,
        Self::RandomWrite,
        Self::MixedIo,
        Self::SustainedWrite,
        Self::SyncLatency,
        Self::CacheRecovery,
        Self::IoInterference,
        Self::IntegerSingle,
        Self::IntegerMulti,
        Self::Float,
        Self::Simd,
        Self::Matrix,
        Self::Sort,
        Self::Compression,
        Self::Decompression,
        Self::Crypto,
        Self::Branch,
        Self::Cache,
        Self::MemoryRead,
        Self::MemoryWrite,
        Self::MemoryCopy,
        Self::PointerChase,
        Self::Allocation,
        Self::MemoryIntegrity,
        Self::GpuCompute,
        Self::GpuFp16,
        Self::GpuMatrix,
        Self::GpuUpload,
        Self::GpuDownload,
        Self::GpuBandwidth,
        Self::GpuReduction,
        Self::GpuGraphics,
        Self::VramIntegrity,
        Self::Json,
        Self::Text,
        Self::ImageResize,
        Self::ImageCodec,
        Self::Database,
        Self::FileCompress,
        Self::FileExtract,
        Self::FileCopy,
        Self::SmallFiles,
        Self::VideoEncode,
        Self::CodeCompile,
        Self::Productivity,
    ];
    pub fn category(self) -> Category {
        match self {
            Self::SequentialRead
            | Self::SequentialWrite
            | Self::RandomRead
            | Self::RandomWrite
            | Self::MixedIo
            | Self::SustainedWrite
            | Self::SyncLatency
            | Self::CacheRecovery
            | Self::IoInterference => Category::Storage,
            Self::IntegerSingle
            | Self::IntegerMulti
            | Self::Float
            | Self::Simd
            | Self::Matrix
            | Self::Sort
            | Self::Compression
            | Self::Decompression
            | Self::Crypto
            | Self::Branch
            | Self::Cache => Category::Cpu,
            Self::MemoryRead
            | Self::MemoryWrite
            | Self::MemoryCopy
            | Self::PointerChase
            | Self::Allocation
            | Self::MemoryIntegrity => Category::Memory,
            Self::GpuCompute
            | Self::GpuFp16
            | Self::GpuMatrix
            | Self::GpuUpload
            | Self::GpuDownload
            | Self::GpuBandwidth
            | Self::GpuReduction
            | Self::GpuGraphics
            | Self::VramIntegrity => Category::Gpu,
            _ => Category::Workloads,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::SequentialRead => "Sequential read",
            Self::SequentialWrite => "Sequential write",
            Self::RandomRead => "Random read",
            Self::RandomWrite => "Random write",
            Self::MixedIo => "Mixed random I/O",
            Self::SustainedWrite => "Sustained write",
            Self::SyncLatency => "Filesystem synchronization",
            Self::CacheRecovery => "Write cache recovery",
            Self::IoInterference => "Read/write interference",
            Self::IntegerSingle => "Integer · single thread",
            Self::IntegerMulti => "Integer · parallel",
            Self::Float => "FP64 arithmetic",
            Self::Simd => "Vector dot product",
            Self::Matrix => "Matrix multiplication",
            Self::Sort => "Integer sorting",
            Self::Compression => "DEFLATE compression",
            Self::Decompression => "DEFLATE decompression",
            Self::Crypto => "SHA256 throughput",
            Self::Branch => "Branch heavy traversal",
            Self::Cache => "Cache sensitive traversal",
            Self::MemoryRead => "Memory read",
            Self::MemoryWrite => "Memory write",
            Self::MemoryCopy => "Memory copy",
            Self::PointerChase => "Dependent pointer chase",
            Self::Allocation => "Allocation and deallocation",
            Self::MemoryIntegrity => "Memory integrity",
            Self::GpuCompute => "GPU FP32 compute",
            Self::GpuFp16 => "GPU FP16 compute",
            Self::GpuMatrix => "GPU matrix multiplication",
            Self::GpuUpload => "Host to GPU transfer",
            Self::GpuDownload => "GPU to host transfer",
            Self::GpuBandwidth => "GPU buffer bandwidth",
            Self::GpuReduction => "GPU parallel reduction",
            Self::GpuGraphics => "GPU geometry scene",
            Self::VramIntegrity => "VRAM integrity",
            Self::Json => "JSON parsing",
            Self::Text => "Text processing",
            Self::ImageResize => "Image resizing",
            Self::ImageCodec => "PNG encode / decode",
            Self::Database => "SQLite queries",
            Self::FileCompress => "File compression",
            Self::FileExtract => "File extraction",
            Self::FileCopy => "Large file transfer",
            Self::SmallFiles => "Small file operations",
            Self::VideoEncode => "Video encoding",
            Self::CodeCompile => "Offline code compilation",
            Self::Productivity => "Combined productivity",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::SequentialRead => {
                "Reads successive blocks of the selected file, wrapping at its end. Reports MB/s and completion latency; preparation writes use the same hard budget."
            }
            Self::SequentialWrite => {
                "Writes successive aligned blocks in the selected directory. Reports payload MB/s; preparation and measured writes share a hard cap."
            }
            Self::RandomRead => {
                "Reads uniformly seeded random offsets using the selected block size and queue depth. Reports MB/s, IOPS and completion latency."
            }
            Self::RandomWrite => {
                "Writes uniformly seeded random offsets with configurable blocks and queue depth. Verification and preparation are outside throughput timing."
            }
            Self::MixedIo => {
                "Interleaves seeded random reads and writes at the selected read percentage. All preparation and write operations count toward the write cap."
            }
            Self::SustainedWrite => {
                "Cycles sequential writes to observe sustained throughput and possible cache related drops. Explicit selection and a finite write budget are required."
            }
            Self::SyncLatency => {
                "Measures a write followed by filesystem data synchronization. Microseconds include the write and synchronization; device durability is not independently established."
            }
            Self::CacheRecovery => {
                "Runs two write phases on the same file with a monitored idle interval. Compares recovery within a shared write budget; it does not measure physical SLC capacity."
            }
            Self::IoInterference => {
                "Compares isolated reading, isolated writing and concurrent mixed I/O on one file. Phase differences are intentional and must not be interpreted as unexplained instability."
            }
            Self::IntegerSingle => {
                "One thread executes dependent wrapping integer arithmetic. Output is checked; iterations per second measures this kernel rather than general IPC."
            }
            Self::IntegerMulti => {
                "Runs checked integer kernels on the selected number of Rayon threads. Use thread scaling to inspect parallel efficiency."
            }
            Self::Float => {
                "Executes dependent FP64 multiply add arithmetic. Reports mathematically counted GFLOPS for this scalar kernel."
            }
            Self::Simd => {
                "Computes a vector dot product with runtime selected SSE2 or scalar code. Validates against a scalar reference and records the executed implementation."
            }
            Self::Matrix => {
                "Multiplies deterministic 128 by 128 CPU matrices. Reports GFLOPS using two operations per multiply add."
            }
            Self::Sort => {
                "Sorts deterministic integer data and checks ordering. Reports elements per second; preparing the input is outside timing."
            }
            Self::Compression => {
                "Compresses deterministic in memory data with DEFLATE. MB/s counts original input bytes; use File compression for filesystem work."
            }
            Self::Decompression => {
                "Decompresses a prepared in memory DEFLATE stream. Output bytes are checked against the generated source."
            }
            Self::Crypto => {
                "Hashes deterministic data with SHA256 and checks the digest. Reports input MB/s."
            }
            Self::Branch => {
                "Executes data dependent branches over a deterministic kernel. Reports iterations per second with output validation."
            }
            Self::Cache => {
                "Traverses a cache sensitive working set. Results depend on the configured allocation and detected cache hierarchy."
            }
            Self::MemoryRead => {
                "Reads and checks a bounded working set. Reports payload GB/s; allocations that fit in CPU cache do not establish main memory bandwidth."
            }
            Self::MemoryWrite => {
                "Writes a bounded working set and validates its contents. Select multiple threads to test parallel bandwidth."
            }
            Self::MemoryCopy => {
                "Copies a bounded working set and checks the destination. GB/s counts payload once, while memory traffic includes both reads and writes."
            }
            Self::PointerChase => {
                "Follows a randomized single cycle dependent pointer chain. Reports ns/access; working set scaling reveals possible cache and TLB transitions."
            }
            Self::Allocation => {
                "Allocates and releases bounded buffers. Reports allocations per second, including the allocation work itself."
            }
            Self::MemoryIntegrity => {
                "Writes and verifies deterministic patterns within a bounded process allocation. Passing does not establish whole system or reserved memory stability."
            }
            Self::GpuCompute => {
                "Runs checked FP32 arithmetic in a WGSL compute shader. Reports GFLOPS using GPU timestamps when supported."
            }
            Self::GpuFp16 => {
                "Runs checked half precision arithmetic only on adapters exposing shader FP16. Unsupported devices explicitly skip this test."
            }
            Self::GpuMatrix => {
                "Multiplies deterministic matrices in a compute shader and checks CPU reference output. Reports GFLOPS."
            }
            Self::GpuUpload => {
                "Transfers host data to a GPU buffer and waits for completion. Reports GB/s including host staging and synchronization."
            }
            Self::GpuDownload => {
                "Transfers GPU data to host memory and validates it. Timing includes completion, mapping and the CPU copy."
            }
            Self::GpuBandwidth => {
                "Reads and writes GPU buffers in a compute shader. GB/s counts both input and output traffic."
            }
            Self::GpuReduction => {
                "Performs a workgroup parallel reduction and verifies partial sums. Measures the checked compute kernel rather than generic GPU performance."
            }
            Self::GpuGraphics => {
                "Renders a deterministic offscreen 3D scene with materials, lights, sphere shadows and particles. Reports FPS and frame times independently of VSync and window size."
            }
            Self::VramIntegrity => {
                "Fills the requested GPU allocation with address dependent patterns and verifies every word by readback. Driver managed residency limits claims about physical VRAM coverage."
            }
            Self::Json => {
                "Parses 10,000 generated JSON records and checks known values. Reports input MB/s without network access."
            }
            Self::Text => {
                "Scans generated text and validates a word count predicate. Reports input MB/s."
            }
            Self::ImageResize => {
                "Resizes a deterministic 1024 by 1024 RGB image using Lanczos3. Reports images per second."
            }
            Self::ImageCodec => {
                "Encodes a generated RGB image as PNG and decodes it losslessly. Reports complete verified roundtrips per second."
            }
            Self::Database => {
                "Runs reproducible aggregate queries over 10,000 in memory SQLite rows. No persistent application database is created."
            }
            Self::FileCompress => {
                "Streams the configured file dataset into a gzip archive using bounded buffers. Reports uncompressed MB/s and verifies decoded bytes outside timing."
            }
            Self::FileExtract => {
                "Extracts a prepared gzip file using bounded buffers and verifies all output bytes. Archive preparation and extraction writes share the hard budget."
            }
            Self::FileCopy => {
                "Streams the full configured file size to a new owned file. Memory use stays bounded for large transfers; OS caching can affect buffered MB/s."
            }
            Self::SmallFiles => {
                "Creates the configured file count with deterministic contents distributed across the dataset size. Reports files/s; verification and cleanup are outside timing."
            }
            Self::VideoEncode => {
                "Uses an installed FFmpeg to encode eight generated frames with lossless FFV1. Decoding verifies every pixel; unavailable tools are explicitly reported."
            }
            Self::CodeCompile => {
                "Uses an installed offline rustc to compile 128 generated functions to optimized LLVM IR. Reports builds/s including compiler startup."
            }
            Self::Productivity => {
                "Combines JSON parsing, image resizing, text scanning and SQLite aggregation in one checked cycle. Reports reproducible cycles/s."
            }
        }
    }
    pub fn unit(self) -> &'static str {
        match self {
            Self::SyncLatency => "µs",
            Self::IntegerSingle | Self::IntegerMulti | Self::Branch | Self::Cache => "iterations/s",
            Self::Float
            | Self::Simd
            | Self::Matrix
            | Self::GpuCompute
            | Self::GpuFp16
            | Self::GpuMatrix
            | Self::GpuReduction => "GFLOPS",
            Self::Sort => "elements/s",
            Self::MemoryRead
            | Self::MemoryWrite
            | Self::MemoryCopy
            | Self::MemoryIntegrity
            | Self::GpuUpload
            | Self::GpuDownload
            | Self::GpuBandwidth => "GB/s",
            Self::VramIntegrity => "verified GB/s",
            Self::PointerChase => "ns/access",
            Self::Allocation => "allocations/s",
            Self::GpuGraphics => "FPS",
            Self::ImageResize | Self::ImageCodec => "images/s",
            Self::Database => "queries/s",
            Self::SmallFiles => "files/s",
            Self::VideoEncode => "frames/s",
            Self::CodeCompile => "builds/s",
            Self::Productivity => "cycles/s",
            _ => "MB/s",
        }
    }
    pub fn estimated_seconds(self, c: &Config) -> u64 {
        match self {
            Self::CacheRecovery => c.seconds * 2 + c.recovery_seconds,
            Self::IoInterference => c.seconds * 3,
            _ => c.seconds * c.iterations as u64,
        }
    }
    pub fn resource_bytes(self, c: &Config) -> u64 {
        c.resource_bytes()
            + match self {
                Self::VramIntegrity => c.vram_mib.unwrap_or(256) * MIB + 32 * MIB,
                Self::GpuGraphics => {
                    c.resolution[0] as u64 * c.resolution[1] as u64 * 24 + 32 * MIB
                }
                Self::FileCopy | Self::SmallFiles | Self::FileCompress | Self::FileExtract => {
                    8 * MIB
                }
                Self::VideoEncode => 256 * MIB,
                Self::CodeCompile => 1024 * MIB,
                _ => 0,
            }
    }
    pub fn intensive(self) -> bool {
        matches!(
            self,
            Self::SustainedWrite | Self::CacheRecovery | Self::IoInterference | Self::VramIntegrity
        )
    }
    pub fn uses_files(self) -> bool {
        self.category() == Category::Storage
            || matches!(
                self,
                Self::FileCopy | Self::SmallFiles | Self::FileCompress | Self::FileExtract
            )
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Profile {
    Quick,
    Standard,
    Deep,
    Custom,
}
impl Profile {
    /// Named profiles reset resource/workload settings while preserving the
    /// selected adapter and any stricter user thermal ceiling.
    pub fn apply(self, config: &mut Config) {
        if self == Self::Custom {
            return;
        }
        *config = Config {
            seconds: self.duration(),
            iterations: if self == Self::Standard { 2 } else { 1 },
            adapter: config.adapter,
            adapter_key: config.adapter_key.clone(),
            thermal_limit_c: config
                .thermal_limit_c
                .min(Config::default().thermal_limit_c),
            ..Config::default()
        };
    }
    pub fn duration(self) -> u64 {
        match self {
            Self::Quick => 10,
            Self::Standard => 10,
            Self::Deep => 80,
            Self::Custom => 10,
        }
    }
    pub fn tests(self) -> Vec<Test> {
        match self {
            Self::Quick => vec![
                Test::SequentialRead,
                Test::RandomRead,
                Test::IntegerSingle,
                Test::IntegerMulti,
                Test::Float,
                Test::MemoryRead,
                Test::MemoryCopy,
                Test::PointerChase,
                Test::GpuCompute,
                Test::GpuGraphics,
                Test::Json,
                Test::Compression,
            ],
            _ => Test::ALL.into_iter().filter(|t| !t.intensive()).collect(),
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Config {
    pub seconds: u64,
    pub iterations: u32,
    pub threads: usize,
    pub memory_mib: u64,
    #[serde(default)]
    pub working_set_kib: Option<u64>,
    pub file_mib: u64,
    #[serde(default = "default_file_count")]
    pub file_count: u32,
    pub write_budget_mib: u64,
    pub block_kib: usize,
    pub queue_depth: usize,
    pub read_percent: u32,
    pub direct: bool,
    pub verify: bool,
    pub seed: u64,
    pub adapter: usize,
    #[serde(default)]
    pub adapter_key: Option<String>,
    pub resolution: [u32; 2],
    pub thermal_limit_c: f32,
    pub intensity: u32,
    #[serde(default = "default_recovery")]
    pub recovery_seconds: u64,
    #[serde(default)]
    pub stress: bool,
    #[serde(default)]
    pub combined: bool,
    #[serde(default)]
    pub combined_tests: Vec<Test>,
    #[serde(default)]
    pub vram_mib: Option<u64>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            seconds: 10,
            iterations: 1,
            threads: std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(16),
            memory_mib: 128,
            working_set_kib: None,
            file_mib: 64,
            file_count: default_file_count(),
            write_budget_mib: 256,
            block_kib: 1024,
            queue_depth: 1,
            read_percent: 70,
            direct: true,
            verify: true,
            seed: 0x1234abcd,
            adapter: 0,
            adapter_key: None,
            resolution: [1280, 720],
            thermal_limit_c: 85.0,
            intensity: 100,
            recovery_seconds: 30,
            stress: false,
            combined: false,
            combined_tests: vec![],
            vram_mib: None,
        }
    }
}
fn default_file_count() -> u32 {
    4096
}
fn default_recovery() -> u64 {
    30
}
impl Config {
    pub fn working_set_bytes(&self) -> u64 {
        self.working_set_kib
            .map_or(self.memory_mib * MIB, |k| k * 1024)
    }
    pub fn validate(&self) -> Result<()> {
        if !(1..=3600).contains(&self.seconds) || !(1..=10).contains(&self.iterations) {
            return Err(Error::Invalid(
                "duration 1 to 3600 s; iterations 1 to 10".into(),
            ));
        }
        if !(1..=256).contains(&self.threads) || !(1..=64).contains(&self.queue_depth) {
            return Err(Error::Invalid(
                "threads 1 to 256; queue depth 1 to 64".into(),
            ));
        }
        if self
            .working_set_kib
            .is_some_and(|k| !(4..=8192 * 1024).contains(&k))
        {
            return Err(Error::Invalid(
                "working set override must be 4 KiB to 8 GiB".into(),
            ));
        }
        if !(1..=65536).contains(&self.file_count)
            || !(1..=8192).contains(&self.memory_mib)
            || !(1..=1_048_576).contains(&self.file_mib)
            || self.write_budget_mib < self.file_mib
            || self.write_budget_mib > 4_194_304
        {
            return Err(Error::Invalid(
                "invalid allocation or write budget (budget must cover preparation)".into(),
            ));
        }
        if self.block_kib < 4
            || self.block_kib > 4096
            || !self.block_kib.is_multiple_of(4)
            || self.file_mib * MIB < (self.block_kib * 1024) as u64
        {
            return Err(Error::Invalid(
                "block must be a multiple of 4 KiB, 4 to 4096 KiB, and fit the file".into(),
            ));
        }
        if self.read_percent > 100
            || !(1..=100).contains(&self.intensity)
            || !(40.0..=110.0).contains(&self.thermal_limit_c)
            || ![[1280, 720], [1920, 1080], [2560, 1440], [3840, 2160]].contains(&self.resolution)
        {
            return Err(Error::Invalid(
                "invalid ratio, intensity, thermal ceiling or resolution".into(),
            ));
        }
        if self.recovery_seconds > 3600 || self.vram_mib.is_some_and(|v| v == 0 || v > 32768) {
            return Err(Error::Invalid(
                "recovery pause 0 to 3600 s; VRAM allocation 1 to 32768 MiB".into(),
            ));
        }
        Ok(())
    }
    pub fn resource_bytes(&self) -> u64 {
        self.working_set_bytes() * 4 + (self.queue_depth * self.block_kib * 1024 * 2) as u64
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PhaseAnnotation {
    pub label: String,
    pub wall_s: f64,
    pub sample_start: usize,
    pub elapsed_s: Option<f64>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Telemetry {
    pub wall_s: f64,
    pub cpu_percent: Option<f32>,
    pub background_cpu_percent: Option<f32>,
    pub available_memory_bytes: u64,
    pub temperatures: Vec<hardware::Sensor>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub test: Test,
    pub config: Config,
    pub directory: PathBuf,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sample {
    pub elapsed_s: f64,
    pub value: f64,
    pub bytes: u64,
    pub operations: u64,
    /// Completed storage writes in this window, excluding preparation.
    #[serde(default)]
    pub write_bytes: Option<u64>,
    pub latency_us: Option<f64>,
    pub temperature_c: Option<f32>,
    pub clock_mhz: Option<u64>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Latency {
    pub min_us: f64,
    pub mean_us: f64,
    pub p50_us: f64,
    pub p95_us: f64,
    pub p99_us: f64,
    pub p999_us: f64,
    pub max_us: f64,
    pub histogram: Vec<(f64, u64)>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkResult {
    pub test: Test,
    pub version: u32,
    pub config: Config,
    pub unit: String,
    pub lower_is_better: bool,
    pub samples: Vec<Sample>,
    pub summary: statistics::Summary,
    pub latency: Option<Latency>,
    pub duration_s: f64,
    pub bytes: u64,
    pub host_write_bytes: u64,
    pub achieved_queue_depth: Option<f64>,
    pub implementation: String,
    pub limitations: Vec<String>,
    pub findings: Vec<diagnostics::Finding>,
    #[serde(default)]
    pub phases: Vec<PhaseAnnotation>,
    #[serde(default)]
    pub telemetry: Vec<Telemetry>,
    #[serde(default)]
    pub analysis: analysis::Analysis,
    #[serde(default)]
    pub metadata: std::collections::BTreeMap<String, String>,
}
impl BenchmarkResult {
    /// Mixed runs need evidence of both directions. Preparation writes are
    /// deliberately excluded. A missing legacy write count is not a zero.
    pub fn mix_warning(&self) -> Option<&'static str> {
        const ONE_SIDED: &str = "Only one I/O direction completed.";
        const UNKNOWN: &str = "Read and write totals could not be verified.";
        if self.test != Test::MixedIo || !(1..100).contains(&self.config.read_percent) {
            return None;
        }
        if self
            .limitations
            .iter()
            .any(|s| s.starts_with("Incomplete mix."))
        {
            return Some(ONE_SIDED);
        }
        let mut read = 0_u128;
        let mut written = 0_u128;
        let mut unknown = 0_u128;
        for sample in &self.samples {
            match sample.write_bytes {
                Some(n) if n <= sample.bytes => {
                    read += u128::from(sample.bytes - n);
                    written += u128::from(n);
                }
                Some(_) => return Some(UNKNOWN),
                None => unknown += u128::from(sample.bytes),
            }
        }
        let block = self.config.block_kib as u128 * 1024;
        let mut totals = [None; 2];
        for (i, (known, bytes_key, ops_key)) in [
            (read, "Read bytes", "Read operations"),
            (written, "Write bytes", "Write operations"),
        ]
        .into_iter()
        .enumerate()
        {
            for (key, multiplier) in [(bytes_key, 1), (ops_key, block)] {
                let Some(value) = self.metadata.get(key) else {
                    continue;
                };
                let Ok(n) = value.parse::<u64>() else {
                    return Some(UNKNOWN);
                };
                let bytes = u128::from(n).checked_mul(multiplier);
                if bytes == Some(0) {
                    return Some(ONE_SIDED);
                }
                let Some(bytes) = bytes else {
                    return Some(UNKNOWN);
                };
                if totals[i].is_some_and(|previous| previous != bytes)
                    || (!self.samples.is_empty() && !(known..=known + unknown).contains(&bytes))
                {
                    return Some(UNKNOWN);
                }
                totals[i] = Some(bytes);
            }
        }
        if let [Some(r), Some(w)] = totals
            && !self.samples.is_empty()
            && r.checked_add(w) != Some(read + written + unknown)
        {
            return Some(UNKNOWN);
        }
        if (read > 0 || totals[0].is_some()) && (written > 0 || totals[1].is_some()) {
            None
        } else if unknown == 0 && read + written > 0 {
            Some(ONE_SIDED)
        } else {
            Some(UNKNOWN)
        }
    }

    pub fn incomplete_mix(&self) -> bool {
        self.mix_warning().is_some()
    }

    pub fn new(test: Test, config: Config, unit: &str, lower: bool, samples: Vec<Sample>) -> Self {
        let values: Vec<_> = samples.iter().map(|s| s.value).collect();
        let summary = statistics::summarize(&values, lower);
        Self {
            test,
            version: BENCHMARK_VERSION,
            config,
            unit: unit.into(),
            lower_is_better: lower,
            duration_s: samples.last().map_or(0.0, |s| s.elapsed_s),
            bytes: samples.iter().map(|s| s.bytes).sum(),
            host_write_bytes: 0,
            achieved_queue_depth: None,
            implementation: String::new(),
            limitations: vec![],
            findings: vec![],
            phases: vec![],
            telemetry: vec![],
            analysis: Default::default(),
            metadata: Default::default(),
            samples,
            summary,
            latency: None,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Event {
    Phase(String),
    Telemetry(Telemetry),
    Sample(Sample),
    Complete(Box<BenchmarkResult>),
    Failed(String),
    Skipped(String),
    Cancelled,
}
pub trait Benchmark {
    fn run(
        &self,
        job: &Job,
        cancel: &Cancellation,
        emit: &mut dyn FnMut(Event),
    ) -> Result<BenchmarkResult>;
}
pub fn rate(amount: u64, seconds: f64) -> f64 {
    if seconds > 0.0 {
        amount as f64 / seconds
    } else {
        0.0
    }
}
/// Reproducible non-cryptographic generator, with zero seed repaired.
pub fn random(state: &mut u64) -> u64 {
    let mut x = (*state).max(1);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    #[test]
    fn normal_profiles_exclude_intensive() {
        for p in [Profile::Quick, Profile::Standard, Profile::Deep] {
            assert!(p.tests().iter().all(|t| !t.intensive()));
        }
    }
    #[test]
    fn named_profiles_reset_custom_resource_budgets() {
        let mut c = Config {
            file_mib: 4096,
            write_budget_mib: 8192,
            memory_mib: 4096,
            block_kib: 16,
            thermal_limit_c: 70.,
            adapter: 2,
            ..Config::default()
        };
        Profile::Quick.apply(&mut c);
        assert_eq!(
            (c.file_mib, c.write_budget_mib, c.memory_mib),
            (64, 256, 128)
        );
        assert_eq!((c.adapter, c.thermal_limit_c), (2, 70.));
        let before = c.clone();
        Profile::Custom.apply(&mut c);
        assert_eq!(c, before);
        Profile::Standard.apply(&mut c);
        assert_eq!(c.iterations, 2);
    }
    #[test]
    fn all_tests_have_unique_names() {
        let mut names = std::collections::HashSet::new();
        for t in Test::ALL {
            assert!(names.insert(t.name()));
        }
    }
    #[test]
    fn unsafe_configs_rejected() {
        for config in [
            Config {
                queue_depth: 65,
                ..Default::default()
            },
            Config {
                memory_mib: 8193,
                ..Default::default()
            },
            Config {
                write_budget_mib: 1,
                ..Default::default()
            },
            Config {
                block_kib: 6,
                ..Default::default()
            },
            Config {
                thermal_limit_c: f32::NAN,
                ..Default::default()
            },
            Config {
                working_set_kib: Some(u64::MAX),
                ..Default::default()
            },
        ] {
            assert!(config.validate().is_err());
        }
    }
    #[test]
    fn resource_estimates_cover_images_and_file_buffers() {
        let c = Config {
            memory_mib: 1,
            resolution: [3840, 2160],
            file_mib: 64,
            file_count: default_file_count(),
            ..Default::default()
        };
        assert!(Test::GpuGraphics.resource_bytes(&c) >= 3840 * 2160 * 24);
        assert!(Test::FileCopy.resource_bytes(&c) >= 8 * MIB);
    }
}
