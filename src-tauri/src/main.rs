#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod battery;
mod bench;
mod boot;
mod security;
mod display;
mod gaming;
mod devices;
mod wake;
mod downloads;
mod recordings;
mod clean;
mod dupes;
mod mft;
mod net;
mod nvidia;
mod power;
mod privacy;
mod problems;
mod procs;
mod sensors;
mod space;
mod speedtest;
mod startup;
mod sys;
mod uninstall;
mod updater;
mod updates;
mod util;
mod weekly;
mod winsys;

fn main() {
    updater::cleanup();
    if std::env::args().any(|a| a == weekly::ARG) && !weekly::run_check() {
        return;
    }
    if std::env::args().any(|a| a == weekly::OPEN_ARG) {
        weekly::open_clean_next();
    }
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            sys::overview,
            sys::specs,
            sys::drives,
            sys::trim,
            clean::scan,
            clean::clean,
            space::space_scan,
            space::space_cancel,
            space::space_folder,
            space::space_biggest,
            space::reveal,
            uninstall::programs,
            uninstall::program_sizes,
            uninstall::uninstall,
            uninstall::uninstall_check,
            uninstall::leftovers,
            uninstall::sweep,
            startup::startup_list,
            startup::startup_set,
            procs::processes,
            procs::process_end,
            problems::problems,
            battery::battery,
            boot::boot_times,
            security::security,
            display::displays,
            devices::device_problems,
            wake::wake_info,
            downloads::old_downloads,
            recordings::recordings,
            problems::memory_test,
            gaming::gaming_list,
            gaming::gaming_set,
            dupes::dupes_scan,
            dupes::dupes_cancel,
            power::power_plans,
            power::hibernation,
            power::hibernation_set,
            power::power_plan_set,
            net::connection,
            net::flush_dns,
            winsys::win_status,
            winsys::restore_point_create,
            winsys::restore_enable,
            winsys::open_windows,
            updater::app_update_check,
            updater::app_installed,
            updater::app_update_install,
            updates::updates_list,
            updates::update_app,
            speedtest::speed_test,
            bench::bench,
            sensors::sensors,
            nvidia::nv_cache,
            nvidia::nv_cache_set,
            privacy::privacy_list,
            privacy::privacy_set,
            util::account_check,
            gaming::gaming_ready,
            weekly::weekly_status,
            weekly::weekly_set,
            weekly::weekly_launch_page
        ])
        .run(tauri::generate_context!())
        .expect("error while running Telemetry");
}
