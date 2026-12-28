//! The graphics card's own clock, load and heat, so that a trace can tell a card
//! that slowed down from a scene that grew. Only the trace's writer thread reads
//! it, once for each row of frames: the driver's files take up to 0.2 ms each.
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The PCI vendor and device of the adapter that draws.
pub(crate) type Adapter = [u32; 2];

#[derive(Default)]
pub(super) struct Card(Option<(Adapter, Option<Files>)>);

struct Files {
    device: PathBuf,
    sensors: Option<PathBuf>,
}

impl Card {
    /// Null on every system that has no such files.
    pub fn read(&mut self, adapter: Option<Adapter>) -> Value {
        let Some(adapter) = adapter.filter(|_| cfg!(target_os = "linux")) else {
            return Value::Null;
        };
        self.read_in(Path::new("/sys/class/drm"), adapter)
    }

    fn read_in(&mut self, root: &Path, adapter: Adapter) -> Value {
        if self.0.as_ref().is_none_or(|(known, _)| *known != adapter) {
            self.0 = Some((adapter, Files::find(root, adapter)));
        }
        self.0.as_ref().and_then(|(_, files)| files.as_ref()).map_or(Value::Null, Files::read)
    }
}

impl Files {
    fn find(root: &Path, [vendor, device]: Adapter) -> Option<Self> {
        let is = |p: &Path, name: &str, wanted: u32| {
            std::fs::read_to_string(p.join(name)).ok()
                .and_then(|s| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()) == Some(wanted)
        };
        let mut same = std::fs::read_dir(root).ok()?.flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
            .map(|e| e.path().join("device"))
            .filter(|p| is(p, "vendor", vendor) && is(p, "device", device));
        // Two equal cards cannot be told apart by these numbers.
        let (Some(device), None) = (same.next(), same.next()) else { return None };
        let sensors = std::fs::read_dir(device.join("hwmon")).ok()
            .and_then(|mut all| all.next()?.ok()).map(|e| e.path());
        Some(Self { device, sensors })
    }

    fn read(&self) -> Value {
        let number = |p: PathBuf| std::fs::read_to_string(p).ok()?.trim().parse::<f64>().ok();
        let sensor = |names: &[&str], unit: f64| {
            names.iter().find_map(|name| number(self.sensors.as_ref()?.join(name))).map(|v| v / unit)
        };
        let all = [
            ("clock_mhz", sensor(&["freq1_input"], 1e6)),
            ("load_percent", number(self.device.join("gpu_busy_percent"))),
            ("temp_c", sensor(&["temp1_input"], 1e3)),
            // Processor and graphics share this power on a laptop.
            ("power_w", sensor(&["power1_average", "power1_input"], 1e6)),
        ];
        if all.iter().all(|(_, v)| v.is_none()) {
            return Value::Null;
        }
        Value::Object(all.into_iter().map(|(k, v)| (k.to_owned(), json!(v))).collect())
    }
}

#[test]
fn the_card_is_read_where_its_files_are_and_nowhere_else() {
    let root = tempfile::tempdir().unwrap();
    let device = root.path().join("renderD128/device");
    let sensors = device.join("hwmon/hwmon7");
    std::fs::create_dir_all(&sensors).unwrap();
    let write = |p: PathBuf, s: &str| std::fs::write(p, s).unwrap();
    write(device.join("vendor"), "0x1002\n");
    write(device.join("device"), "0x1681\n");
    let mine = [0x1002, 0x1681];
    // A card without any of the files says nothing.
    assert!(Card::default().read_in(root.path(), mine).is_null());
    write(device.join("gpu_busy_percent"), "97\n");
    write(sensors.join("freq1_input"), "800000000\n");
    write(sensors.join("temp1_input"), "94000\n");
    let mut card = Card::default();
    let row = card.read_in(root.path(), mine);
    assert_eq!(row, json!({"clock_mhz": 800., "load_percent": 97., "temp_c": 94., "power_w": null}));
    assert!(card.read_in(root.path(), [0x10de, 1]).is_null(), "another card");
    // It follows the values and does not look for the folder again.
    write(sensors.join("freq1_input"), "2200000000\n");
    assert_eq!(card.read_in(root.path(), mine)["clock_mhz"], 2200.);
    assert!(Card::default().read_in(&root.path().join("none"), mine).is_null());
    assert!(Card::default().read(None).is_null());
}
