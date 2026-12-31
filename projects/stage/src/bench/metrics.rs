//! P8 性能探测的系统指标：进程内存、进程启动年龄、系统信息、DXGI 显存与 wgpu 分配器报告。
//!
//! 指标严格区分来源：进程内存与显存绝不混用；不可得的指标返回带原因的错误文本，
//! 由报告写成 null 并在 missing 中说明，不伪造数值。

use serde_json::{Value, json};
use stage::render::GpuContext;

/// 一次进程内存采样（K32GetProcessMemoryInfo）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessMemory {
    pub working_set_bytes: u64,
    /// PROCESS_MEMORY_COUNTERS.PagefileUsage：已提交的私有字节。
    pub private_bytes: u64,
    pub peak_working_set_bytes: u64,
    pub page_fault_count: u32,
}

impl ProcessMemory {
    pub fn to_json(self) -> Value {
        json!({
            "working_set_bytes": self.working_set_bytes,
            "private_bytes": self.private_bytes,
            "peak_working_set_bytes": self.peak_working_set_bytes,
            "page_fault_count": self.page_fault_count,
            "source": "Win32 K32GetProcessMemoryInfo（本进程）",
        })
    }
}

/// 一个显存分段的预算与用量（DXGI_QUERY_VIDEO_MEMORY_INFO）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSegment {
    pub budget_bytes: u64,
    pub current_usage_bytes: u64,
    pub available_for_reservation_bytes: u64,
    pub current_reservation_bytes: u64,
}

impl VideoSegment {
    pub fn to_json(self) -> Value {
        json!({
            "budget_bytes": self.budget_bytes,
            "current_usage_bytes": self.current_usage_bytes,
            "available_for_reservation_bytes": self.available_for_reservation_bytes,
            "current_reservation_bytes": self.current_reservation_bytes,
        })
    }
}

/// 一次 DXGI 显存采样：适配器级用量与预算（覆盖使用该适配器的全部进程）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoMemorySample {
    pub local: Option<VideoSegment>,
    pub non_local: Option<VideoSegment>,
    pub errors: Vec<String>,
}

impl VideoMemorySample {
    pub fn to_json(&self) -> Value {
        json!({
            "local": self.local.map(VideoSegment::to_json),
            "non_local": self.non_local.map(VideoSegment::to_json),
            "errors": self.errors,
        })
    }
}

/// 显存与进程指标采集器；DXGI 适配器按 wgpu 选中的适配器名匹配。
pub struct MetricsContext {
    probe: Option<VideoMemoryProbe>,
    probe_error: Option<String>,
}

impl MetricsContext {
    pub fn new(context: &GpuContext) -> Self {
        match VideoMemoryProbe::new(&context.info.name) {
            Ok(probe) => Self {
                probe: Some(probe),
                probe_error: None,
            },
            Err(error) => Self {
                probe: None,
                probe_error: Some(error),
            },
        }
    }

    /// 显存探针描述（适配器身份、内存容量与查询 API）；不可用时为 null 并附原因。
    pub fn probe_json(&self) -> Value {
        match &self.probe {
            Some(probe) => probe.descriptor_json(),
            None => Value::Null,
        }
    }

    pub fn probe_error(&self) -> Option<&str> {
        self.probe_error.as_deref()
    }

    /// 采样一次：进程内存、DXGI 显存、wgpu 分配器；缺失项写入 missing 并给出原因。
    pub fn sample(&self, context: &GpuContext) -> Value {
        let mut missing = serde_json::Map::new();
        let process = match process_memory() {
            Ok(memory) => memory.to_json(),
            Err(error) => {
                missing.insert("process_memory".into(), Value::String(error));
                Value::Null
            }
        };
        let video_memory = match &self.probe {
            Some(probe) => match probe.sample() {
                Ok(sample) => {
                    if !sample.errors.is_empty() {
                        missing.insert("video_memory_segments".into(), json!(sample.errors));
                    }
                    sample.to_json()
                }
                Err(error) => {
                    missing.insert("video_memory".into(), Value::String(error));
                    Value::Null
                }
            },
            None => {
                missing.insert(
                    "video_memory".into(),
                    Value::String(
                        self.probe_error
                            .clone()
                            .unwrap_or_else(|| "未创建 DXGI 显存探针".into()),
                    ),
                );
                Value::Null
            }
        };
        let allocator = match allocator_metrics(context) {
            Ok(metrics) => metrics,
            Err(error) => {
                missing.insert("wgpu_allocator".into(), Value::String(error));
                Value::Null
            }
        };
        json!({
            "process": process,
            "video_memory": video_memory,
            "wgpu_allocator": allocator,
            "missing": Value::Object(missing),
        })
    }
}

/// 读取本进程内存计数；失败返回原因。
pub fn process_memory() -> Result<ProcessMemory, String> {
    process_memory_impl()
}

/// 当前宿主本地时间标签；失败时为 null。
pub fn local_time_json() -> Value {
    match stage::environment::host_local_time() {
        Ok(sample) => Value::String(sample.format()),
        Err(_) => Value::Null,
    }
}

/// 环境信息：版本、构建配置、系统、CPU、后端与适配器。
pub fn environment_info(context: &GpuContext) -> Value {
    json!({
        "stage_version": env!("CARGO_PKG_VERSION"),
        "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "platform": std::env::consts::OS,
        "os": os_description(),
        "cpu_identifier": std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".into()),
        "logical_processors": std::thread::available_parallelism().map(|n| n.get()).ok(),
        "process_id": std::process::id(),
        "backend": {
            "name": context.info.name,
            "backend": context.info.backend,
            "device_type": context.info.device_type,
            "driver": context.info.driver,
            "software": context.info.software,
            "max_texture_dimension_2d": context.max_texture_dimension_2d,
        },
    })
}

/// wgpu 设备分配器报告；后端不支持时返回原因。
pub fn allocator_metrics(context: &GpuContext) -> Result<Value, String> {
    let report = context
        .device
        .generate_allocator_report()
        .ok_or_else(|| "wgpu 后端未提供分配器报告（generate_allocator_report 返回 None）".to_string())?;
    Ok(json!({
        "total_allocated_bytes": report.total_allocated_bytes,
        "total_reserved_bytes": report.total_reserved_bytes,
        "allocation_count": report.allocations.len(),
        "block_count": report.blocks.len(),
        "source": "wgpu Device::generate_allocator_report（本进程 wgpu 分配）",
    }))
}

#[cfg(windows)]
mod platform {
    use core::ffi::c_void;
    use std::mem::MaybeUninit;

    use super::{ProcessMemory, VideoMemorySample, VideoSegment};

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform_id: u32,
        csd_version: [u16; 128],
    }

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const IID_IDXGIFACTORY1: Guid = Guid {
        data1: 0x770a_ae78,
        data2: 0xf26f,
        data3: 0x4dba,
        data4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
    };
    const IID_IDXGIADAPTER3: Guid = Guid {
        data1: 0x6459_67a4,
        data2: 0x1392,
        data3: 0x4310,
        data4: [0xa7, 0x98, 0x80, 0x53, 0xce, 0x3e, 0x93, 0xfd],
    };

    #[repr(C)]
    struct AdapterDesc1 {
        description: [u16; 128],
        vendor_id: u32,
        device_id: u32,
        subsys_id: u32,
        revision: u32,
        dedicated_video_memory: usize,
        dedicated_system_memory: usize,
        shared_system_memory: usize,
        luid_low: u32,
        luid_high: i32,
        flags: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct VideoMemoryInfo {
        budget: u64,
        current_usage: u64,
        available_for_reservation: u64,
        current_reservation: u64,
    }

    type EnumAdapters1Fn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    type GetDesc1Fn = unsafe extern "system" fn(*mut c_void, *mut AdapterDesc1) -> i32;
    type QueryInterfaceFn =
        unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
    type QueryVideoMemoryInfoFn =
        unsafe extern "system" fn(*mut c_void, u32, u32, *mut VideoMemoryInfo) -> i32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            size: u32,
        ) -> i32;
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
    }

    #[link(name = "dxgi")]
    unsafe extern "system" {
        fn CreateDXGIFactory1(riid: *const Guid, factory: *mut *mut c_void) -> i32;
    }

    pub fn process_memory() -> Result<ProcessMemory, String> {
        let mut counters: ProcessMemoryCounters = unsafe { std::mem::zeroed() };
        counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        // SAFETY: 传入本进程伪句柄与有效缓冲，API 只写入该缓冲。
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        if ok == 0 {
            return Err("K32GetProcessMemoryInfo 返回失败".into());
        }
        Ok(ProcessMemory {
            working_set_bytes: counters.working_set_size as u64,
            private_bytes: counters.pagefile_usage as u64,
            peak_working_set_bytes: counters.peak_working_set_size as u64,
            page_fault_count: counters.page_fault_count,
        })
    }

    pub fn os_description() -> String {
        let mut info = MaybeUninit::<OsVersionInfoW>::zeroed();
        let size = std::mem::size_of::<OsVersionInfoW>() as u32;
        // SAFETY: RtlGetVersion 写入调用方结构；先填结构大小。
        unsafe {
            let pointer = info.as_mut_ptr();
            (*pointer).size = size;
            let status = RtlGetVersion(pointer);
            let info = info.assume_init();
            if status == 0 {
                return format!("Windows {}.{}.{}", info.major, info.minor, info.build);
            }
        }
        std::env::consts::OS.to_string()
    }

    /// 持有 IDXGIAdapter3 COM 指针与适配器描述；Drop 时 Release。
    pub struct VideoMemoryProbe {
        adapter3: *mut c_void,
        description: String,
        vendor_id: u32,
        device_id: u32,
        dedicated_video_memory_bytes: u64,
        shared_system_memory_bytes: u64,
        luid_low: u32,
        luid_high: i32,
        selection: &'static str,
    }

    impl Drop for VideoMemoryProbe {
        fn drop(&mut self) {
            if !self.adapter3.is_null() {
                // SAFETY: adapter3 是 QueryInterface 返回的有效 COM 指针。
                unsafe {
                    let release: ReleaseFn = std::mem::transmute(vtable_entry(self.adapter3, 2));
                    release(self.adapter3);
                }
            }
        }
    }

    // SAFETY: COM 指针仅在本进程单线程采样中使用；不跨线程共享。
    unsafe impl Send for VideoMemoryProbe {}

    unsafe fn vtable_entry(object: *mut c_void, index: usize) -> *const c_void {
        // SAFETY: 调用方保证 object 为有效 COM 接口指针，index 在该接口虚表范围内。
        unsafe {
            let vtable = *(object as *const *const *const c_void);
            *vtable.add(index)
        }
    }

    fn utf16_to_string(raw: &[u16]) -> String {
        let end = raw.iter().position(|value| *value == 0).unwrap_or(raw.len());
        String::from_utf16_lossy(&raw[..end])
    }

    struct ComRelease(*mut c_void);

    impl Drop for ComRelease {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: 指针来自成功的 COM 调用。
                unsafe {
                    let release: ReleaseFn = std::mem::transmute(vtable_entry(self.0, 2));
                    release(self.0);
                }
            }
        }
    }

    impl VideoMemoryProbe {
        pub fn new(target_name: &str) -> Result<Self, String> {
            let mut factory: *mut c_void = std::ptr::null_mut();
            // SAFETY: 传入有效 IID 与输出指针。
            let hr = unsafe { CreateDXGIFactory1(&IID_IDXGIFACTORY1, &mut factory) };
            if hr < 0 || factory.is_null() {
                return Err(format!(
                    "CreateDXGIFactory1 失败：HRESULT 0x{:08X}",
                    hr as u32
                ));
            }
            let factory = ComRelease(factory);
            let target = target_name.trim().to_lowercase();
            let mut names = Vec::new();
            let mut exact: Option<(ComRelease, AdapterDesc1, &'static str)> = None;
            let mut partial: Option<(ComRelease, AdapterDesc1, &'static str)> = None;
            for index in 0..32u32 {
                let mut adapter: *mut c_void = std::ptr::null_mut();
                // SAFETY: factory 有效；EnumAdapters1 在 index 12。
                let enumerate: EnumAdapters1Fn =
                    unsafe { std::mem::transmute(vtable_entry(factory.0, 12)) };
                let hr = unsafe { enumerate(factory.0, index, &mut adapter) };
                if hr < 0 {
                    break;
                }
                if adapter.is_null() {
                    continue;
                }
                let adapter = ComRelease(adapter);
                let mut desc: AdapterDesc1 = unsafe { std::mem::zeroed() };
                // SAFETY: IDXGIAdapter1::GetDesc1 在 index 10。
                let describe: GetDesc1Fn =
                    unsafe { std::mem::transmute(vtable_entry(adapter.0, 10)) };
                if unsafe { describe(adapter.0, &mut desc) } < 0 {
                    continue;
                }
                let description = utf16_to_string(&desc.description);
                let lowered = description.trim().to_lowercase();
                names.push(description.clone());
                if lowered == target && exact.is_none() {
                    exact = Some((adapter, desc, "exact_name"));
                    break;
                }
                if partial.is_none()
                    && !target.is_empty()
                    && (lowered.contains(&target) || target.contains(&lowered))
                {
                    partial = Some((adapter, desc, "partial_name"));
                }
            }
            let (adapter, desc, selection) = exact.or(partial).ok_or_else(|| {
                format!(
                    "DXGI 未找到与 wgpu 适配器「{target_name}」匹配的适配器；可见适配器：[{}]",
                    names.join("、")
                )
            })?;
            let mut adapter3: *mut c_void = std::ptr::null_mut();
            // SAFETY: QueryInterface 在 index 0，IID 为 IDXGIAdapter3。
            let query: QueryInterfaceFn = unsafe { std::mem::transmute(vtable_entry(adapter.0, 0)) };
            let hr = unsafe { query(adapter.0, &IID_IDXGIADAPTER3, &mut adapter3) };
            if hr < 0 || adapter3.is_null() {
                return Err(format!(
                    "适配器「{}」不支持 IDXGIAdapter3：HRESULT 0x{:08X}",
                    utf16_to_string(&desc.description),
                    hr as u32
                ));
            }
            Ok(Self {
                adapter3,
                description: utf16_to_string(&desc.description),
                vendor_id: desc.vendor_id,
                device_id: desc.device_id,
                dedicated_video_memory_bytes: desc.dedicated_video_memory as u64,
                shared_system_memory_bytes: desc.shared_system_memory as u64,
                luid_low: desc.luid_low,
                luid_high: desc.luid_high,
                selection,
            })
        }

        pub fn descriptor_json(&self) -> serde_json::Value {
            serde_json::json!({
                "api": "DXGI IDXGIAdapter3::QueryVideoMemoryInfo",
                "adapter_description": self.description,
                "vendor_id": self.vendor_id,
                "device_id": self.device_id,
                "dedicated_video_memory_bytes": self.dedicated_video_memory_bytes,
                "shared_system_memory_bytes": self.shared_system_memory_bytes,
                "luid": format!("0x{:08x}:0x{:08x}", self.luid_high as u32, self.luid_low),
                "selection": self.selection,
                "semantics": "适配器级 CurrentUsage/Budget（覆盖全部使用该适配器的进程）；非本进程独占显存",
            })
        }

        pub fn sample(&self) -> Result<VideoMemorySample, String> {
            let mut errors = Vec::new();
            let local = self.query(0).map_err(|error| {
                errors.push(format!("local：{error}"));
                error
            }).ok();
            let non_local = self.query(1).map_err(|error| {
                errors.push(format!("non_local：{error}"));
                error
            }).ok();
            if local.is_none() && non_local.is_none() {
                return Err(errors.join("；"));
            }
            Ok(VideoMemorySample {
                local,
                non_local,
                errors,
            })
        }

        fn query(&self, segment_group: u32) -> Result<VideoSegment, String> {
            let mut info = VideoMemoryInfo::default();
            // SAFETY: QueryVideoMemoryInfo 在 IDXGIAdapter3 虚表 index 14（继承链含 3 个额外方法）。
            let query: QueryVideoMemoryInfoFn =
                unsafe { std::mem::transmute(vtable_entry(self.adapter3, 14)) };
            let hr = unsafe { query(self.adapter3, 0, segment_group, &mut info) };
            if hr < 0 {
                return Err(format!("QueryVideoMemoryInfo 失败：HRESULT 0x{:08X}", hr as u32));
            }
            Ok(VideoSegment {
                budget_bytes: info.budget,
                current_usage_bytes: info.current_usage,
                available_for_reservation_bytes: info.available_for_reservation,
                current_reservation_bytes: info.current_reservation,
            })
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{ProcessMemory, VideoMemorySample};

    pub fn process_memory() -> Result<ProcessMemory, String> {
        Err("仅 Windows 支持 K32GetProcessMemoryInfo".into())
    }

    pub fn os_description() -> String {
        std::env::consts::OS.to_string()
    }

    pub struct VideoMemoryProbe;

    impl VideoMemoryProbe {
        pub fn new(_target_name: &str) -> Result<Self, String> {
            Err("仅 Windows 支持 DXGI 显存查询".into())
        }

        pub fn descriptor_json(&self) -> serde_json::Value {
            serde_json::Value::Null
        }

        pub fn sample(&self) -> Result<VideoMemorySample, String> {
            Err("仅 Windows 支持 DXGI 显存查询".into())
        }
    }
}

use platform::{VideoMemoryProbe, os_description};

fn process_memory_impl() -> Result<ProcessMemory, String> {
    platform::process_memory()
}

