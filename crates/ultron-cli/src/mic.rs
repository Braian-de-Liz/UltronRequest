//! Microfone pelo `cpal`: o stream vive numa thread própria (no Windows ele
//! não pode trocar de thread) e entrega blocos de áudio mono em `f32`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample};
use tokio::sync::mpsc::UnboundedSender;
use ultron_voice::listen::downmix;

/// Microfone aberto. Fecha ao sair do escopo.
pub struct Mic {
    pub name: String,
    pub rate: u32,
    stop: Arc<AtomicBool>,
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn device_name(device: &cpal::Device) -> String {
    device
        .description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| String::from("(sem nome)"))
}

/// Nomes dos microfones do sistema.
pub fn devices() -> Result<Vec<String>, String> {
    let host = cpal::default_host();
    let devices = host.input_devices().map_err(|e| e.to_string())?;
    Ok(devices.map(|d| device_name(&d)).collect())
}

/// O microfone padrão ou o primeiro cujo nome contém `wanted`.
fn pick(wanted: Option<&str>) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    let Some(wanted) = wanted.map(str::to_lowercase).filter(|w| !w.is_empty()) else {
        return host
            .default_input_device()
            .ok_or_else(|| String::from("nenhum microfone encontrado"));
    };
    host.input_devices()
        .map_err(|e| e.to_string())?
        .find(|d| device_name(d).to_lowercase().contains(&wanted))
        .ok_or_else(|| format!("nenhum microfone com \"{wanted}\" no nome (veja `ultron devices`)"))
}

/// Abre o microfone e manda os blocos (mono, na taxa `Mic::rate`) para `tx`.
pub fn open(wanted: Option<&str>, tx: UnboundedSender<Vec<f32>>) -> Result<Mic, String> {
    let wanted = wanted.map(str::to_owned);
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(String, u32), String>>();
    let flag = stop.clone();
    std::thread::Builder::new()
        .name(String::from("ultron-mic"))
        .spawn(move || {
            let stream = match start(wanted.as_deref(), tx) {
                Ok((stream, name, rate)) => {
                    let _ = ready_tx.send(Ok((name, rate)));
                    stream
                }
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                    return;
                }
            };
            while !flag.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(200));
            }
            drop(stream);
        })
        .map_err(|e| e.to_string())?;
    let (name, rate) = ready_rx
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| String::from("o microfone não respondeu"))??;
    Ok(Mic { name, rate, stop })
}

fn start(
    wanted: Option<&str>,
    tx: UnboundedSender<Vec<f32>>,
) -> Result<(cpal::Stream, String, u32), String> {
    let device = pick(wanted)?;
    let name = device_name(&device);
    let supported = device
        .default_input_config()
        .map_err(|e| format!("{name}: {e}"))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let rate = config.sample_rate;
    let channels = usize::from(config.channels);
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, channels, tx),
        SampleFormat::I16 => build::<i16>(&device, config, channels, tx),
        SampleFormat::I32 => build::<i32>(&device, config, channels, tx),
        SampleFormat::U16 => build::<u16>(&device, config, channels, tx),
        SampleFormat::I8 => build::<i8>(&device, config, channels, tx),
        SampleFormat::U8 => build::<u8>(&device, config, channels, tx),
        other => return Err(format!("{name}: formato de áudio {other} não suportado")),
    }
    .map_err(|e| format!("{name}: {e}"))?;
    stream.play().map_err(|e| format!("{name}: {e}"))?;
    Ok((stream, name, rate))
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    tx: UnboundedSender<Vec<f32>>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: cpal::FromSample<T>,
{
    device.build_input_stream::<T, _, _>(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            let samples: Vec<f32> = data.iter().map(|s| s.to_sample::<f32>()).collect();
            let _ = tx.send(downmix(&samples, channels));
        },
        |err| eprintln!("ultron: microfone: {err}"),
        None,
    )
}
