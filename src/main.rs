mod app;
mod benchmark;
mod capture;
mod config;
mod emulator;
mod ocr;
mod theme;
mod translation;
mod ui;

use app::XSubApp;
use eframe::egui;
use std::env;

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliAction {
    Help,
    Version,
    GameWindow,
    LiveFieldTest { live: bool, offline: bool },
    TestEmulator { live: bool },
    Benchmark,
    Gui,
}

fn print_usage(program: &str) {
    println!("Kullanim: {} [SECENEK]", program);
    println!("Secenekler:");
    println!("  -h, --help                 Bu yardim mesajini gosterir ve cikar");
    println!("  -V, --version              Surum bilgisini gosterir ve cikar");
    println!("  -t, --test-emulator        Oyun emulatoru + OCR testini offline mock ceviri ile calistirir");
    println!("      --live                 --test-emulator veya --live-field-test ile canli ceviriyi zorlar");
    println!("      --offline              --test-emulator veya --live-field-test ile offline mock ceviri kullanir");
    println!("  -b, --benchmark, --test-perf  Algoritma performans benchmark testini calistirir");
    println!("  -l, --live-field-test      Canli masaustu pencere yakalama saha testini calistirir");
    println!("      --game-window          PS5 oyun simule penceresini tek basina baslatir");
}

fn parse_cli_action(args: &[String]) -> Result<CliAction, String> {
    let tail = if args.len() > 1 { &args[1..] } else { &[] };
    if tail.is_empty() {
        return Ok(CliAction::Gui);
    }

    let mut action: Option<CliAction> = None;
    let mut live_flag = false;
    let mut offline_flag = false;

    for arg in tail {
        match arg.as_str() {
            "-h" | "--help" => return Ok(CliAction::Help),
            "-V" | "--version" => return Ok(CliAction::Version),
            "--live" => live_flag = true,
            "--offline" => offline_flag = true,
            "--game-window" => {
                if action.is_some() {
                    return Err(format!("Cakisan CLI secenegi: {}", arg));
                }
                action = Some(CliAction::GameWindow);
            }
            "-l" | "--live-field-test" => {
                if action.is_some() {
                    return Err(format!("Cakisan CLI secenegi: {}", arg));
                }
                action = Some(CliAction::LiveFieldTest {
                    live: false,
                    offline: false,
                });
            }
            "-t" | "--test-emulator" => {
                if action.is_some() {
                    return Err(format!("Cakisan CLI secenegi: {}", arg));
                }
                action = Some(CliAction::TestEmulator { live: false });
            }
            "-b" | "--benchmark" | "--test-perf" => {
                if action.is_some() {
                    return Err(format!("Cakisan CLI secenegi: {}", arg));
                }
                action = Some(CliAction::Benchmark);
            }
            unknown => {
                return Err(format!("Bilinmeyen CLI argumani: {}", unknown));
            }
        }
    }

    if live_flag && offline_flag {
        return Err("--live ve --offline ayni anda kullanilamaz".to_string());
    }

    match action {
        Some(CliAction::TestEmulator { .. }) => Ok(CliAction::TestEmulator { live: live_flag }),
        Some(CliAction::LiveFieldTest { .. }) => Ok(CliAction::LiveFieldTest {
            live: live_flag,
            offline: offline_flag,
        }),
        Some(other) => {
            if live_flag || offline_flag {
                Err("--live/--offline yalnizca --test-emulator veya --live-field-test ile kullanilabilir".to_string())
            } else {
                Ok(other)
            }
        }
        None => Err("--live/--offline yalnizca --test-emulator veya --live-field-test ile kullanilabilir".to_string()),
    }
}

#[tokio::main]
async fn main() -> eframe::Result {
    let args: Vec<String> = env::args().collect();
    let program = args.first().map(String::as_str).unwrap_or("x-sub");

    let action = match parse_cli_action(&args) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("[HATA] {}", err);
            print_usage(program);
            std::process::exit(2);
        }
    };

    match action {
        CliAction::Help => {
            print_usage(program);
            Ok(())
        }
        CliAction::Version => {
            println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        CliAction::GameWindow => emulator::run_game_simulator_standalone(),
        CliAction::LiveFieldTest { live, offline } => {
            if !emulator::run_live_desktop_field_test(live, offline).await {
                std::process::exit(1);
            }
            Ok(())
        }
        CliAction::TestEmulator { live } => {
            if !emulator::run_automated_emulator_test(live).await {
                std::process::exit(1);
            }
            Ok(())
        }
        CliAction::Benchmark => {
            let _report = benchmark::run_comprehensive_benchmark();
            Ok(())
        }
        CliAction::Gui => {
            let native_options = eframe::NativeOptions {
                viewport: egui::ViewportBuilder::default()
                    .with_title("X-Sub")
                    .with_inner_size([640.0, 315.0])
                    .with_min_inner_size([560.0, 290.0])
                    .with_resizable(true)
                    .with_transparent(true),
                ..Default::default()
            };

            eframe::run_native(
                "X-Sub",
                native_options,
                Box::new(|cc| Ok(Box::new(XSubApp::new(cc)))),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|x| (*x).to_string()).collect()
    }

    #[test]
    fn test_parse_cli_action_modes() {
        assert_eq!(parse_cli_action(&s(&["x-sub"])), Ok(CliAction::Gui));
        assert_eq!(parse_cli_action(&s(&["x-sub", "--help"])), Ok(CliAction::Help));
        assert_eq!(parse_cli_action(&s(&["x-sub", "-h"])), Ok(CliAction::Help));
        assert_eq!(parse_cli_action(&s(&["x-sub", "--version"])), Ok(CliAction::Version));
        assert_eq!(parse_cli_action(&s(&["x-sub", "-V"])), Ok(CliAction::Version));
        assert_eq!(
            parse_cli_action(&s(&["x-sub", "--benchmark"])),
            Ok(CliAction::Benchmark)
        );
        assert_eq!(
            parse_cli_action(&s(&["x-sub", "-b"])),
            Ok(CliAction::Benchmark)
        );
        assert_eq!(
            parse_cli_action(&s(&["x-sub", "--test-perf"])),
            Ok(CliAction::Benchmark)
        );
        assert_eq!(
            parse_cli_action(&s(&["x-sub", "--game-window"])),
            Ok(CliAction::GameWindow)
        );
        assert_eq!(
            parse_cli_action(&s(&["x-sub", "--live-field-test"])),
            Ok(CliAction::LiveFieldTest {
                live: false,
                offline: false,
            })
        );
        assert_eq!(
            parse_cli_action(&s(&["x-sub", "-l", "--live"])),
            Ok(CliAction::LiveFieldTest {
                live: true,
                offline: false,
            })
        );
        assert_eq!(
            parse_cli_action(&s(&["x-sub", "-l", "--offline"])),
            Ok(CliAction::LiveFieldTest {
                live: false,
                offline: true,
            })
        );
        assert_eq!(
            parse_cli_action(&s(&["x-sub", "--test-emulator"])),
            Ok(CliAction::TestEmulator { live: false })
        );
        assert_eq!(
            parse_cli_action(&s(&["x-sub", "-t", "--offline"])),
            Ok(CliAction::TestEmulator { live: false })
        );
        assert_eq!(
            parse_cli_action(&s(&["x-sub", "-t", "--live"])),
            Ok(CliAction::TestEmulator { live: true })
        );
    }

    #[test]
    fn test_parse_cli_action_rejects_unknown_and_conflicts() {
        assert!(parse_cli_action(&s(&["x-sub", "--unknown"])).is_err());
        assert!(parse_cli_action(&s(&["x-sub", "--live"])).is_err());
        assert!(parse_cli_action(&s(&["x-sub", "-t", "--live", "--offline"])).is_err());
        assert!(parse_cli_action(&s(&["x-sub", "-b", "--live"])).is_err());
        assert!(parse_cli_action(&s(&["x-sub", "-b", "-t"])).is_err());
    }
}
