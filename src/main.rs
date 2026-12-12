use g321_control::{Result, battery, open_target, target};
use hidapi::HidApi;
use std::{env, process::ExitCode};
fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let mode = match args.as_slice() {
        [] => "inspect",
        [mode] if mode == "inspect" || mode == "battery" => mode,
        _ => return Err("사용법: g321-control [inspect|battery]".into()),
    };
    let api = HidApi::new()?;

    for info in api
        .device_list()
        .filter(|i| (i.vendor_id(), i.product_id()) == (0x046d, 0x0b39))
    {
        println!(
            "MI_{:02}  {:04X}:{:04X}  {}",
            info.interface_number(),
            info.usage_page(),
            info.usage(),
            if target(info) {
                "배터리 대상"
            } else {
                "제외"
            }
        );
    }
    let device = open_target(&api)?;
    if mode == "battery" {
        println!("헤드셋 응답 확인 · 배터리 {}%", battery(&device)?);
    } else {
        let mut descriptor = [0; 4096];
        let n = device.get_report_descriptor(&mut descriptor)?;
        println!("Windows 재구성 HID Report Descriptor ({n} bytes)");
        for chunk in descriptor[..n].chunks(16) {
            println!("{chunk:02X?}");
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
