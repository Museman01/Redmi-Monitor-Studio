use std::{env, io::{self, Write}, process, thread, time::Duration};
fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["devices", "-l"] => println!("List of devices attached\n192.0.2.1:5555 device model:MiTV-MFFU1\n192.0.2.3:5555 offline\nusb123 device model:phone"),
        ["mdns", "services"] => println!("List of discovered mdns services\nmonitor _adb._tcp 192.0.2.1:5555\nother _adb-tls-connect._tcp 192.0.2.7:37777"),
        ["connect", "192.0.2.2:5555"] => thread::sleep(Duration::from_secs(5)),
        ["connect", "192.0.2.4:5555"] => { eprintln!("authorization denied"); process::exit(1); }
        ["connect", _] => println!("connected"),
        ["-s", "192.0.2.3:5555", "get-state"] => println!("offline"),
        ["-s", _, "get-state"] => println!("device"),
        ["-s", "192.0.2.8:5555", "shell", "getprop", "ro.serialno"] => println!("unknown"),
        ["-s", _, "shell", "getprop", "ro.serialno"] => println!("fixture-device-42"),
        ["-s", _, "shell", "getprop", "ro.hardware"] => println!("fixture-hardware"),
        ["-s", _, "shell", "getprop", "ro.board.platform"] => println!("fixture-platform"),
        ["-s", _, "shell", "pm", "path", "mitv.service"] => println!("package:/system/fixture.apk"),
        ["-s", address, "shell", query] if query.starts_with("printf 'RMS-PROPS-1") => {
            if *address=="192.0.2.9:5555" { println!("RMS-PROPS-1\nwrong\nRMS-END"); }
            else if ["192.0.2.12:5555","192.0.2.13:5555","192.0.2.14:5555"].contains(address) { println!("RMS-PROPS-1\nFuture-Monitor\nfixture/fingerprint\n15\nfalse\nRMS-END"); }
            else if *address=="192.0.2.10:5555" { println!("RMS-PROPS-1\nMiTV-MFFU1\nfixture/fingerprint\n14\n\nRMS-END"); }
            else {println!("RMS-PROPS-1\nMiTV-MFFU1\nfixture/fingerprint\n14\nfalse\nRMS-END");}
        }
        ["-s", address, "shell", query] if query.starts_with("printf 'RMS-PICTURE-1") => {
            // Only accept the exact fixed read-only sequence; unexpected writes fail.
            let keys=["mitv.tvplayer.hdmi.last.source","picture_mode","picture_backlight","xiaomi_picture_backlight","picture_brightness","picture_contrast","picture_saturation","picture_sharpness","picture_hue","picture_red_gain","picture_green_gain","picture_blue_gain","picture_content_adaptive","mitv.tvplayer.hdmi.last.source","picture_mode"];
            let expected=format!("printf 'RMS-PICTURE-1\\n' && {} && printf 'RMS-PICTURE-END\\n'",keys.iter().map(|k|format!("settings get global {k}")).collect::<Vec<_>>().join(" && "));
            if *query!=expected {process::exit(3)}
            if *address=="192.0.2.13:5555" {println!("RMS-PICTURE-1\nnull\nnull\n{}\nnull\nnull\nRMS-PICTURE-END",vec!["null";11].join("\n"));return}
            let source_after=if *address=="192.0.2.11:5555"{"23"}else{"29"};
            println!("RMS-PICTURE-1\n29\n14\n65\n66\n50\n51\n52\n53\nnull\n-5\n0\nbad\n1\n{source_after}\n14\nRMS-PICTURE-END");
        }
        ["-s", "192.0.2.12:5555"|"192.0.2.13:5555", "shell", "getprop", "ro.product.model"] => println!("Future-Monitor"),
        ["-s", "192.0.2.14:5555", "shell", "getprop", "ro.product.model"] => println!("Different-Monitor"),
        ["-s", _, "shell", "getprop", "ro.product.model"] => println!("MiTV-MFFU1"),
        ["-s", _, "shell", "getprop", "ro.build.fingerprint"] => println!("fixture/fingerprint"),
        ["-s", _, "shell", "getprop", "ro.build.version.release"] => println!("14"),
        ["-s", _, "shell", "uname", "-r"] => println!("5.15"),
        ["-s", _, "shell", "wm", "size"] => println!("Physical size: 1920x1080"),
        ["-s", _, "shell", "wm", "density"] => println!("Physical density: 320"),
        ["-s", _, "shell", "getprop", "ro.feature.graphics_4kui"] => println!("false"),
        ["-s", _, "shell", "settings", "get", "global", "mitv.tvplayer.hdmi.last.source"] => println!("29"),
        ["-s", "192.0.2.5:5555", "shell", "cat", "/proc/asound/pcm"] => {
            io::stdout().write_all(&[0xff]).unwrap();
        }
        ["-s", "192.0.2.6:5555", "shell", "cat", "/proc/asound/pcm"] => {
            io::stdout().write_all(&vec![b'x'; 2*1024*1024+1]).unwrap();
        }
        ["-s", _, "shell", "cat", "/proc/asound/pcm"] => println!("模拟音频设备"),
        ["-s", _, "shell", "am", "start", "-a", "com.xiaomi.mitv.tvplayer.EXTSRC_PLAY",
            "-n", "com.xiaomi.mitv.tvplayer/.ExternalSourceActivity", "--ei", "input", "29",
            "-f", "0x10000000"] => println!("Starting: Intent"),
        _ => { eprintln!("unexpected fixture arguments: {args:?}"); process::exit(2); }
    }
}
