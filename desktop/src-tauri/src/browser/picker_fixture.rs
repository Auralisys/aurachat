//! Isolated WebView2 smoke test: no app setup, login, network, production profile or chat.
use super::{clip_controls, picker_script};
use crate::browser::{capture_png, run_script};
use serde_json::Value;
use tauri::{webview::WebviewBuilder, LogicalPosition, LogicalSize, Webview, WebviewUrl};
use windows::Win32::{Foundation::HWND, Graphics::Gdi::*, UI::HiDpi::GetDpiForWindow};

async fn fixture(page: Webview) -> Result<(), String> {
    let js = |s: &str| run_script(&page, s.to_owned());
    js("document.documentElement.style.background='#345678';document.body.innerHTML='<button id=\"target\" style=\"position:fixed;inset:10px auto auto 10px\">Before</button>';true").await?;
    let started = run_script(&page, picker_script("fixture","start",&Value::from("#8b3fe0"))?).await?;
    if !started.is_object() { return Err("WebView2 did not mount the picker".into()); }
    clip_controls(&page, vec![[100.0,100.0,150.0,40.0,8.0]]).await?;
    let (tx,rx)=tokio::sync::oneshot::channel();
    page.with_webview(move |platform| { unsafe {
        let mut hwnd=HWND::default();
        let region=CreateRectRgn(0,0,0,0);
        let valid=platform.controller().ParentWindow(&mut hwnd).is_ok() && GetWindowRgn(hwnd,region).0!=0 && {
            let px=|v: f64| (v*f64::from(GetDpiForWindow(hwnd))/96.0).round() as i32;
            PtInRegion(region,px(20.0),px(20.0)).as_bool() && !PtInRegion(region,px(130.0),px(120.0)).as_bool()
        };
        let _=DeleteObject(region.into());let _=tx.send(valid);
    }}).map_err(|e| e.to_string())?;
    if !rx.await.map_err(|e| e.to_string())? { return Err("Wrong native cutout".into()); }
    if js("document.querySelector('#target').textContent='After';document.elementFromPoint(15,15).textContent").await? != "After" {
        return Err("The live site no longer updates or hits its button".into());
    }
    let png=capture_png(&page).await?;
    let image=image::load_from_memory_with_format(&png,image::ImageFormat::Png).map_err(|e|e.to_string())?.to_rgb8();
    if image.get_pixel(image.width()*130/600,image.height()*120/400).0 != [0x34,0x56,0x78] {
        return Err("The trusted control cutout must not cover the page in CapturePreview".into());
    }
    run_script(&page,picker_script("fixture","stop",&Value::Null)?).await?;
    clip_controls(&page,Vec::new()).await?;
    Ok(())
}

#[test]
#[ignore = "opens a hidden, dedicated Windows WebView2 fixture"]
fn live_webview_controls() {
    let mut ctx=tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier="dev.aurachat.live-picker-fixture".into();
    let (tx,rx)=std::sync::mpsc::channel();
    let app=tauri::Builder::default().any_thread().setup(move |app| {
        let window=tauri::window::WindowBuilder::new(app,"fixture").visible(false).inner_size(640.0,480.0).build()?;
        let handle=app.handle().clone();
        tauri::async_runtime::spawn(async move {
            let test=async {
                let builder=WebviewBuilder::new("fixture-page",WebviewUrl::External("about:blank".parse().unwrap())).incognito(true);
                let page=window.add_child(builder,LogicalPosition::new(0,0),LogicalSize::new(600,400)).map_err(|e|e.to_string())?;
                fixture(page).await
            };
            let result=tokio::time::timeout(std::time::Duration::from_secs(30),test).await.map_err(|e|e.to_string()).and_then(|r|r);
            let _=tx.send(result);handle.exit(0);
        });
        Ok(())
    }).build(ctx).unwrap();
    app.run_return(|_,_|{});rx.recv().unwrap().unwrap();
}
