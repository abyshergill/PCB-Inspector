use super::{theme, Action, Ctx, NetCfg};
use crate::net::Protocol;
use eframe::egui;
use std::path::PathBuf;

pub struct HardwareState {
    out_host: String,
    out_port: u16,
    out_protocol: Protocol,
    out_interval: u64,
    pub out_status: String,
    in_host: String,
    in_port: u16,
    pub in_protocol: Protocol,
    pub in_status: String,
    show_help: bool,
}

impl Default for HardwareState {
    fn default() -> Self {
        Self {
            out_host: "192.168.0.10".into(),
            out_port: 5000,
            out_protocol: Protocol::Udp,
            out_interval: 1000,
            out_status: "Status: Idle".into(),
            in_host: "0.0.0.0".into(),
            in_port: 6000,
            in_protocol: Protocol::Udp,
            in_status: "Status: Not Listening".into(),
            show_help: false,
        }
    }
}

const HELP: &str = "\
Mode 1 — Software-Dominant (this app triggers the PLC)
  The app sends the text TRIGGER\\n to the PLC's Host/Port at the chosen interval
  and captures + inspects a frame each time the packet is sent successfully.
  Use 'Send Test Trigger Now' to verify connectivity first.

Mode 2 — Hardware-Dominant (the PLC/sensor triggers this app)
  The app listens on a TCP or UDP port. Every non-empty UDP datagram, or every
  chunk of bytes received on a TCP connection, triggers one capture + inspection.
  Use 'Bind Host' 0.0.0.0 to accept from any network adapter.
  'Send Simulated Signal' fires a local test packet at the running listener.

Batch Testing
  Run a single saved image, or a whole folder, through the same inspection
  pipeline without a camera.

If the inspection is still busy when a trigger arrives (more than 4 queued),
the trigger is skipped rather than building up unbounded work.";

fn proto_combo(ui: &mut egui::Ui, id: &str, p: &mut Protocol) {
    egui::ComboBox::from_id_salt(id).selected_text(p.label()).show_ui(ui, |ui| {
        ui.selectable_value(p, Protocol::Udp, "UDP");
        ui.selectable_value(p, Protocol::Tcp, "TCP");
    });
}

impl HardwareState {
    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        if ui.button("How to Sync Hardware (Instructions)").clicked() {
            self.show_help = true;
        }
        let mut open = self.show_help;
        egui::Window::new("How to Sync Hardware").open(&mut open).show(cx.egui, |ui| {
            ui.label(HELP);
        });
        self.show_help = open;

        let out_cfg = NetCfg {
            host: self.out_host.trim().to_string(),
            port: self.out_port,
            protocol: self.out_protocol,
            interval_ms: self.out_interval,
        };
        let in_cfg = NetCfg {
            host: self.in_host.trim().to_string(),
            port: self.in_port,
            protocol: self.in_protocol,
            interval_ms: 0,
        };

        ui.add_space(6.0);
        theme::card(ui, "Mode 1: Software-Dominant (Outbound Trigger to PLC)", |ui| {
            egui::Grid::new("out_grid").num_columns(2).show(ui, |ui| {
                ui.label("Host/IP:");
                ui.text_edit_singleline(&mut self.out_host);
                ui.end_row();
                ui.label("Port:");
                ui.add(egui::DragValue::new(&mut self.out_port).range(1..=65535));
                ui.end_row();
                ui.label("Protocol:");
                proto_combo(ui, "out_proto", &mut self.out_protocol);
                ui.end_row();
                ui.label("Capture Interval (ms):");
                ui.add(egui::DragValue::new(&mut self.out_interval).range(10..=600_000).speed(10));
                ui.end_row();
            });
            ui.horizontal(|ui| {
                if ui.add(theme::primary("Start")).clicked() {
                    cx.actions.push(Action::StartOutbound(out_cfg.clone()));
                }
                if ui.button("Stop").clicked() {
                    cx.actions.push(Action::StopOutbound);
                }
                if ui.button("Send Test Trigger Now").clicked() {
                    cx.actions.push(Action::TestTrigger(out_cfg.clone()));
                }
            });
            ui.label(theme::muted(&self.out_status));
        });

        ui.add_space(8.0);
        theme::card(ui, "Mode 2: Hardware-Dominant (Inbound Trigger from PLC/Sensor)", |ui| {
            egui::Grid::new("in_grid").num_columns(2).show(ui, |ui| {
                ui.label("Bind Host:");
                ui.text_edit_singleline(&mut self.in_host);
                ui.end_row();
                ui.label("Port:");
                ui.add(egui::DragValue::new(&mut self.in_port).range(1..=65535));
                ui.end_row();
                ui.label("Protocol:");
                proto_combo(ui, "in_proto", &mut self.in_protocol);
                ui.end_row();
            });
            ui.horizontal(|ui| {
                if ui.add(theme::primary("Listen")).clicked() {
                    cx.actions.push(Action::StartInbound(in_cfg.clone()));
                }
                if ui.button("Stop").clicked() {
                    cx.actions.push(Action::StopInbound);
                }
                if ui.button("Send Simulated Signal (Self-Test)").clicked() {
                    cx.actions.push(Action::SelfTestInbound(in_cfg.clone()));
                }
            });
            ui.label(theme::muted(&self.in_status));
        });

        ui.add_space(8.0);
        theme::card(ui, "Batch Testing (no camera needed)", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Upload Single Image").clicked() {
                    if let Some(f) = rfd::FileDialog::new()
                        .add_filter("Images", crate::config::IMAGE_EXTENSIONS)
                        .pick_file()
                    {
                        cx.actions.push(Action::BatchImage(f));
                    }
                }
                if ui.button("Upload Folder").clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        cx.actions.push(Action::BatchFolder(PathBuf::from(d)));
                    }
                }
            });
        });
    }
}
