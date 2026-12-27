use super::*;
use crate::tr;

/// A registry entry whose backend is llama.cpp rather than the bridge.
pub(super) fn llama_entry(model: &str) -> Option<ModelInfo> {
    Engine::registry()
        .into_iter()
        .find(|entry| entry.id == model && entry.backend == "llama.cpp")
}

pub fn is_llama_model(model: &str) -> bool {
    llama_entry(model).is_some()
}

pub(super) fn llama_files(model: &str) -> Option<Vec<String>> {
    llama_entry(model).map(|entry| entry.files).filter(|files| !files.is_empty())
}

pub(super) fn llama_root() -> PathBuf {
    config::data_dir().join("llama")
}

pub(super) fn llama_model_dir(model: &str) -> PathBuf {
    llama_root().join("models").join(model.replace('/', "__"))
}

pub(super) fn llama_log() -> PathBuf {
    config::data_dir().join("llama.log")
}

pub(super) fn download_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(None)
        .build()
        .into()
}

pub(super) fn no_window(command: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

#[derive(Clone, Copy)]
pub(super) struct LlamaVariant {
    name: &'static str,
    asset: &'static str,
    cudart: Option<&'static str>,
    gpu: bool,
}

pub(super) fn cpu_variant() -> LlamaVariant {
    LlamaVariant {
        name: "cpu",
        asset: "llama-{build}-bin-win-cpu-x64.zip",
        cudart: None,
        gpu: false,
    }
}

pub(super) fn cuda_135_variant() -> LlamaVariant {
    LlamaVariant {
        name: "cuda-13.5",
        asset: "llama-{build}-bin-win-cuda-13.5-x64.zip",
        cudart: Some("cudart-llama-bin-win-cuda-13.5-x64.zip"),
        gpu: true,
    }
}

pub(super) fn cuda_124_variant() -> LlamaVariant {
    LlamaVariant {
        name: "cuda-12.4",
        asset: "llama-{build}-bin-win-cuda-12.4-x64.zip",
        cudart: Some("cudart-llama-bin-win-cuda-12.4-x64.zip"),
        gpu: true,
    }
}

/// NVIDIA driver major version from `nvidia-smi`, when an NVIDIA GPU exists.
pub(super) fn nvidia_driver() -> Option<u32> {
    let mut command = Command::new("nvidia-smi");
    command.args([
        "--query-gpu=driver_version",
        "--format=csv,noheader",
    ]);
    let output = no_window(&mut command).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.lines().next()?.trim();
    version.split('.').next()?.parse().ok()
}

/// CUDA 13 builds need driver 580 or newer; CUDA 12.4 needs 551 or newer.
pub(super) fn llama_variant() -> LlamaVariant {
    match std::env::var("TENCA_LLAMA_VARIANT").ok().as_deref() {
        Some("cpu") => return cpu_variant(),
        Some("cuda-13.5") => return cuda_135_variant(),
        Some("cuda-12.4") => return cuda_124_variant(),
        _ => {}
    }
    match nvidia_driver() {
        Some(major) if major >= 580 => cuda_135_variant(),
        Some(major) if major >= 551 => cuda_124_variant(),
        _ => cpu_variant(),
    }
}

pub(super) fn unpack_archive(url: &str, dest: &Path, name: &str) -> Result<()> {
    let archive = dest.join(name);
    let response = download_agent()
        .get(url)
        .call()
        .map_err(|_| {
            anyhow!(
                "{}",
                tr!(
                    "Couldn't download llama.cpp from {url}. Check your internet connection.",
                    url = url
                )
            )
        })?;
    let mut reader = response.into_body().into_reader();
    let mut file = File::create(&archive).context(tr!("Couldn't save the llama.cpp archive."))?;
    std::io::copy(&mut reader, &mut file).context(tr!("Couldn't save the llama.cpp archive."))?;
    drop(file);
    let script = format!(
        "Expand-Archive -Force -Path '{}' -DestinationPath '{}'",
        archive.display(),
        dest.display()
    );
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-Command", &script]);
    let status = no_window(&mut command)
        .status()
        .context(tr!("Couldn't unpack llama.cpp."))?;
    let _ = std::fs::remove_file(&archive);
    anyhow::ensure!(
        status.success(),
        "{}",
        tr!("Couldn't unpack llama.cpp.")
    );
    Ok(())
}

pub(super) fn spawn_llama(
    server: &Path,
    main: &Path,
    mmproj: Option<&Path>,
    port: u16,
    model: &str,
    gpu: bool,
) -> Result<Child> {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(llama_log())
        .context(tr!("Couldn't open the llama.cpp log."))?;
    let mut command = Command::new(server);
    command.arg("-m").arg(main);
    if let Some(mmproj) = mmproj {
        command.arg("--mmproj").arg(mmproj);
    }
    command.args(["--host", "127.0.0.1", "--port"]);
    command.arg(port.to_string());
    command.args(["--alias", model]);
    if gpu {
        command.args(["-ngl", "99"]);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log));
    no_window(&mut command)
        .spawn()
        .context(tr!("Couldn't start llama-server."))
}

/// Downloads and unpacks llama-server for one variant when it is not there yet.
pub(super) fn ensure_llama_server(variant: LlamaVariant) -> Result<PathBuf> {
    let dir = llama_root().join(format!("bin-{}", variant.name));
    let server = dir.join("llama-server.exe");
    if server.is_file() {
        return Ok(server);
    }
    std::fs::create_dir_all(&dir).context(tr!("Couldn't create the llama.cpp folder."))?;
    let base = format!(
        "https://github.com/ggml-org/llama.cpp/releases/download/{build}/",
        build = LLAMA_BUILD
    );
    unpack_archive(
        &format!("{base}{}", variant.asset.replace("{build}", LLAMA_BUILD)),
        &dir,
        "llama.zip",
    )?;
    if let Some(cudart) = variant.cudart {
        unpack_archive(&format!("{base}{cudart}"), &dir, "cudart.zip")
            .context(tr!("llama.cpp needs the CUDA runtime files"))?;
    }
    anyhow::ensure!(
        server.is_file(),
        "{}",
        tr!("The llama.cpp archive doesn't contain llama-server.exe.")
    );
    Ok(server)
}

pub(super) fn download_llama_files(engine: &Engine, model: &str, files: &[String]) -> Result<()> {
    let dir = llama_model_dir(model);
    std::fs::create_dir_all(&dir).context(tr!("Couldn't create the model folder."))?;
    for file in files {
        let dest = dir.join(file);
        if dest.metadata().map(|meta| meta.len() > 1_000_000).unwrap_or(false) {
            continue;
        }
        let url = format!("https://huggingface.co/{model}/resolve/main/{file}");
        let response = download_agent()
            .get(&url)
            .call()
            .map_err(|_| {
                anyhow!(
                    "{}",
                    tr!(
                        "Couldn't download {file}. Check your internet connection.",
                        file = file
                    )
                )
            })?;
        let total = response
            .headers()
            .get("content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let mut reader = response.into_body().into_reader();
        let partial = dest.with_extension("part");
        let mut out =
            File::create(&partial).context(tr!("Couldn't write the model file."))?;
        let mut buffer = vec![0u8; 64 * 1024];
        let mut downloaded = 0u64;
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            out.write_all(&buffer[..read])?;
            downloaded += read as u64;
            if let Ok(mut shared) = engine.inner.lock() {
                shared.downloads.insert(
                    model.to_string(),
                    DownloadState {
                        downloaded,
                        total,
                        file: file.clone(),
                    },
                );
            }
        }
        out.flush()?;
        drop(out);
        std::fs::rename(&partial, &dest)?;
    }
    Ok(())
}

impl Engine {
    pub(super) fn start_llama(&self, config: EngineConfig) -> Result<()> {
        let model = config.model.clone();
        let files = llama_files(&model)
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr!(
                        "{model} doesn't have downloadable llama.cpp files in the registry.",
                        model = model
                    )
                )
            })?;
        let dir = llama_model_dir(&model);
        let main = dir.join(&files[0]);
        anyhow::ensure!(
            main.is_file(),
            "{}",
            tr!(
                "{model} is not downloaded yet. Use Download in Settings first.",
                model = model
            )
        );
        let mmproj = files.get(1).map(|file| dir.join(file));

        let variant = llama_variant();
        let server = ensure_llama_server(variant)?;
        let mut child = spawn_llama(&server, &main, mmproj.as_deref(), config.port, &model, variant.gpu)?;

        if variant.gpu {
            // A CUDA build can fail right away when the driver or the runtime
            // DLLs are missing; give it a moment and retry on the CPU build.
            std::thread::sleep(Duration::from_millis(2500));
            if let Ok(Some(status)) = child.try_wait() {
                eprintln!(
                    "llama.cpp {} exited early ({status}); falling back to cpu",
                    variant.name
                );
                let cpu = cpu_variant();
                let server = ensure_llama_server(cpu)?;
                child = spawn_llama(&server, &main, mmproj.as_deref(), config.port, &model, false)?;
            }
        }

        if let Ok(mut shared) = self.inner.lock() {
            shared.error = None;
            shared.custom_phase = None;
            shared.owned_model = Some(model.clone());
            shared.last_health = None;
            shared.llama = Some(LlamaProcess { child, model });
        }
        Ok(())
    }
}
