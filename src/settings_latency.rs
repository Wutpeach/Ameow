//! Finite, opt-in settings-open trace for the owned native fixture.
use gpui::BackgroundExecutor;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows::Win32::Foundation::HWND;

struct Trace {
    start: Instant,
    root: PathBuf,
    step: u64,
    label: String,
    marks: Mutex<Vec<(&'static str, f64)>>,
}
thread_local! { static CURRENT: RefCell<Option<Arc<Trace>>> = const {RefCell::new(None)}; }

pub(crate) fn begin(root: &Path, step: u64, label: &str) -> Result<(), String> {
    if !std::fs::read(root.join(".ameow-owned-native-acceptance"))
        .is_ok_and(|bytes| bytes == b"Ameow private native fixture")
    {
        return Err("Latency probe requires an owned native fixture".into());
    }
    CURRENT.with(|current| {
        *current.borrow_mut() = Some(Arc::new(Trace {
            start: Instant::now(),
            root: root.into(),
            step,
            label: label.into(),
            marks: Mutex::new(Vec::new()),
        }));
    });
    mark("command-dispatch");
    Ok(())
}
pub(crate) fn mark(stage: &'static str) -> bool {
    CURRENT.with(|current| {
        if let Some(trace) = current.borrow().as_ref() {
            let mut marks = trace.marks.lock().unwrap();
            if !marks.iter().any(|(name, _)| *name == stage) {
                marks.push((stage, trace.start.elapsed().as_secs_f64() * 1000.));
                return true;
            }
        }
        false
    })
}
pub(crate) fn shown(target: HWND, executor: &BackgroundExecutor) {
    mark("native-show-return");
    let Some(trace) = CURRENT.with(|current| current.borrow().clone()) else {
        return;
    };
    let target = target.0 as isize;
    executor.spawn(async move{
        let result=(||->Result<serde_json::Value,String>{
            unsafe {windows::Win32::Graphics::Dwm::DwmFlush()}.map_err(|e|e.to_string())?;
            let compositor_ms=trace.start.elapsed().as_secs_f64()*1000.;
            let deadline=Instant::now()+Duration::from_secs(5);
            let (image,observed_ms)=loop{
                let image=ameow_next::screen_capture::capture_window(target)?;
                let observed_ms=trace.start.elapsed().as_secs_f64()*1000.;
                let opaque=image.rgba.chunks_exact(4).filter(|p|p[3]>200).count();
                let min=image.rgba.chunks_exact(4).filter(|p|p[3]>200).map(|p|p[0]).min().unwrap_or(0);
                let max=image.rgba.chunks_exact(4).filter(|p|p[3]>200).map(|p|p[0]).max().unwrap_or(0);
                if opaque>image.width as usize*image.height as usize/2 && max.saturating_sub(min)>20 {break(image,observed_ms);}
                if Instant::now()>deadline{return Err("No nonempty settings frame before deadline".into());}
            };
            let path=trace.root.join(format!("latency-{}.png",trace.step));
            image::save_buffer(&path,&image.rgba,image.width,image.height,image::ColorType::Rgba8).map_err(|e|e.to_string())?;
            Ok(serde_json::json!({"compositor_flush_ms":compositor_ms,"first_observed_content_ms":observed_ms,"image":path,"width":image.width,"height":image.height}))
        })();
        let receipt=serde_json::json!({"step":trace.step,"label":trace.label,"marks_ms":*trace.marks.lock().unwrap(),"frame":result,"boundary":"Command dispatch through actual context-menu Settings action. WGC content time is an observation upper bound including observer setup/readback, not exact first present or physical input latency."});
        let _=std::fs::write(trace.root.join(format!("latency-{}.json",trace.step)),serde_json::to_vec_pretty(&receipt).unwrap());
    }).detach();
}
