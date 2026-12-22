//! The camera, microphone and speaker the user picks with each set of displays, put back as those displays return.
//! Off, nothing is watched.
use super::{App, Host, Rc, Value, chrome, json};
use lilo_store::settings::Settings;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    time::{Duration, Instant},
};
use stitch_sdk::window::{Device, DeviceChange, DeviceKind, DeviceWatch, Devices};

pub(super) const ENABLED: &str = "autoDeviceSwitching";
const MEMORY: &str = "deviceSetups";
/// A change this soon after Lilo put a device back is its own echo.
const ECHO: Duration = Duration::from_secs(2);
/// A change this soon after a device came or went is the system's choice, not the user's.
const SETTLING: Duration = Duration::from_secs(3);
/// A dock brings its webcam and its sound a few seconds after its display.
const ARRIVING: Duration = Duration::from_secs(10);
const ROLES: [(DeviceKind, &str); 3] = [
    (DeviceKind::Camera, "camera"),
    (DeviceKind::Microphone, "input"),
    (DeviceKind::Speaker, "output"),
];

/// A set of displays: their names, then the id and name of the device of each role.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Setup {
    label: String,
    devices: [Option<(String, String)>; ROLES.len()],
}

/// The setups known, and the one the displays connected now make.
#[derive(Debug, Default)]
struct Setups {
    known: BTreeMap<String, Setup>,
    key: String,
    label: String,
    applied: Option<Instant>,
    changed: Option<Instant>,
    /// When the displays became these.
    since: Option<Instant>,
}

/// None while the setting is off.
#[derive(Default)]
pub(super) struct Watched(RefCell<Option<(DeviceWatch, Setups)>>);

fn within(at: Option<Instant>, limit: Duration, now: Instant) -> bool {
    at.is_some_and(|at| now.saturating_duration_since(at) < limit)
}

impl Setups {
    fn read(kept: Option<&str>) -> Self {
        let kept = kept.and_then(|kept| json::parse(kept).ok());
        let mut known = BTreeMap::new();
        if let Some(Value::Object(setups)) = &kept {
            for (key, setup) in setups {
                let text = |value: &Value<'_>, key| {
                    let text = value.get(key).and_then(Value::as_str);
                    text.map(str::to_owned)
                };
                let devices = ROLES.map(|(_, role)| {
                    let device = setup.get("devices")?.get(role)?;
                    Some((text(device, "uid")?, text(device, "name")?))
                });
                let label = text(setup, "label").unwrap_or_default();
                known.insert(key.to_string(), Setup { label, devices });
            }
        }
        Self {
            known,
            ..Self::default()
        }
    }

    /// As the Swift app keeps them: `{key: {"label", "devices": {role: {"uid", "name"}}}}`.
    fn write(&self) -> String {
        let mut out = b"{".to_vec();
        for (key, setup) in &self.known {
            if out.len() > 1 {
                out.push(b',');
            }
            json::string(&mut out, key);
            out.extend_from_slice(br#":{"label":"#);
            json::string(&mut out, &setup.label);
            out.extend_from_slice(br#","devices":{"#);
            for ((_, role), device) in ROLES.iter().zip(&setup.devices) {
                let Some((id, name)) = device else { continue };
                if !out.ends_with(b"{") {
                    out.push(b',');
                }
                json::string(&mut out, role);
                out.extend_from_slice(br#":{"uid":"#);
                json::string(&mut out, id);
                out.extend_from_slice(br#","name":"#);
                json::string(&mut out, name);
                out.push(b'}');
            }
            out.extend_from_slice(b"}}");
        }
        out.push(b'}');
        String::from_utf8(out).unwrap_or_default()
    }

    /// `deviceSetupLoaded`: the displays, and the devices kept for them.
    fn event(&self) -> Vec<u8> {
        let mut out = br#"{"event":"deviceSetupLoaded","label":"#.to_vec();
        json::string(&mut out, &self.label);
        if let Some(setup) = self.known.get(&self.key) {
            for ((_, role), device) in ROLES.iter().zip(&setup.devices) {
                if let Some((_, name)) = device {
                    out.push(b',');
                    json::string(&mut out, role);
                    out.push(b':');
                    json::string(&mut out, name);
                }
            }
        }
        out.push(b'}');
        out
    }

    /// `screens` are the displays connected now. The machine's own does not count.
    fn see(&mut self, screens: &[Device], now: Instant) {
        let mut screens: Vec<_> = screens.iter().filter(|screen| !screen.builtin).collect();
        screens.sort_unstable_by_key(|screen| &screen.id);
        let ids: Vec<_> = screens.iter().map(|screen| &*screen.id).collect();
        let key = if ids.is_empty() {
            "builtin".to_owned()
        } else {
            ids.join("+")
        };
        if key != self.key {
            self.key = key;
            let mut names: Vec<_> = screens.iter().map(|screen| &*screen.name).collect();
            names.sort_unstable();
            self.label = names.join(" + ");
            self.since = Some(now);
        }
        self.changed = Some(now);
    }

    /// The devices to put back, for as long as those of a dock still come.
    fn wanted(&self, now: Instant) -> impl Iterator<Item = (DeviceKind, &str)> {
        let setup = self.known.get(&self.key);
        let setup = setup.filter(|_| within(self.since, ARRIVING, now));
        let devices = setup.into_iter().flat_map(|setup| &setup.devices);
        let devices = ROLES.iter().zip(devices);
        devices.filter_map(|((kind, _), device)| Some((*kind, &*device.as_ref()?.0)))
    }

    /// Keeps `device` for these displays, unless the system or Lilo itself chose it.
    fn chosen(&mut self, kind: DeviceKind, device: &Device, now: Instant) -> bool {
        let role = ROLES.iter().position(|&(role, _)| role == kind);
        let automatic = within(self.applied, ECHO, now) || within(self.changed, SETTLING, now);
        let Some(role) = role.filter(|_| !automatic) else {
            return false;
        };
        let setup = self.known.entry(self.key.clone()).or_default();
        setup.label.clone_from(&self.label);
        setup.devices[role] = Some((device.id.clone(), device.name.clone()));
        true
    }
}

fn current(kind: DeviceKind) -> Option<Device> {
    let mut devices = Devices::list(kind).into_iter();
    devices.find(|device| device.default)
}

/// Puts back what is kept for the displays.
fn apply(setups: &mut Setups, now: Instant) {
    let wanted = setups.wanted(now);
    let wanted = wanted.filter(|&(kind, id)| current(kind).is_none_or(|device| device.id != id));
    // One that is not connected is refused.
    let put = wanted.filter(|&(kind, id)| Devices::set_default(kind, id).is_ok());
    if put.count() > 0 {
        setups.applied = Some(now);
    }
}

fn save(settings: &Settings, setups: &Setups) {
    settings.set(MEMORY, Some(&setups.write()));
}

impl App {
    /// Watches the devices, or stops, as the setting says.
    pub fn follow_devices(self: &Rc<Self>) {
        let settings = &self.profiles.home.settings;
        let on = settings.get(ENABLED, |on| on == Some("true"));
        if on == self.devices.0.borrow().is_some() {
            return;
        }
        let watched = on.then(|| {
            let app = Rc::downgrade(self);
            let watch = Devices::on_change(move |change| {
                if let Some(app) = app.upgrade() {
                    app.device_changed(change);
                }
            });
            let mut setups = settings.get(MEMORY, Setups::read);
            let now = Instant::now();
            setups.see(&Devices::list(DeviceKind::Screen), now);
            apply(&mut setups, now);
            watch.map(|watch| (watch, setups))
        });
        let watched = watched.transpose().unwrap_or_else(|error| {
            Host::alert(error);
            None
        });
        self.devices.0.replace(watched);
        chrome::broadcast(&self.device_setup());
    }

    fn device_changed(&self, change: DeviceChange) {
        let mut watched = self.devices.0.borrow_mut();
        let Some((_, setups)) = &mut *watched else {
            return;
        };
        let now = Instant::now();
        let before = setups.event();
        match change {
            DeviceChange::List => {
                setups.see(&Devices::list(DeviceKind::Screen), now);
                apply(setups, now);
            }
            DeviceChange::Default(kind) => {
                if current(kind).is_some_and(|device| setups.chosen(kind, &device, now)) {
                    save(&self.profiles.home.settings, setups);
                }
            }
        }
        let event = setups.event();
        drop(watched);
        if event != before {
            chrome::broadcast(&event);
        }
    }

    fn device_setup(&self) -> Vec<u8> {
        let watched = self.devices.0.borrow();
        let event = watched.as_ref().map(|(_, setups)| setups.event());
        drop(watched);
        event.unwrap_or_else(|| Setups::default().event())
    }
}

impl Host {
    pub(super) fn device_setup(&self, action: &str) {
        if action == "getDeviceSetup" {
            return chrome::send(self.id, &self.app.device_setup());
        }
        if let Some((_, setups)) = &mut *self.app.devices.0.borrow_mut() {
            setups.known.remove(&setups.key);
            save(&self.app.profiles.home.settings, setups);
        }
        chrome::broadcast(&self.app.device_setup());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str, builtin: bool) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
            builtin,
            default: true,
        }
    }

    #[test]
    fn each_set_of_displays_gets_its_devices_back() {
        let own = device("own", "Built-in", true);
        let (left, right) = (device("b", "Left", false), device("a", "Right", false));
        let earbuds = device("earbuds", "Earbuds", false);
        let start = Instant::now();
        let later = |seconds| start + Duration::from_secs(seconds);

        let mut setups = Setups::read(None);
        setups.see(std::slice::from_ref(&own), start);
        assert_eq!(setups.key, "builtin");
        assert_eq!(
            setups.event(),
            br#"{"event":"deviceSetupLoaded","label":""}"#
        );
        setups.see(&[own.clone(), left.clone(), right.clone()], later(20));
        assert_eq!((&*setups.key, &*setups.label), ("a+b", "Left + Right"));

        // The system switched as the displays came, Lilo put a device back, then the user chose.
        assert!(!setups.chosen(DeviceKind::Speaker, &earbuds, later(22)));
        setups.applied = Some(later(29));
        assert!(!setups.chosen(DeviceKind::Speaker, &earbuds, later(30)));
        assert!(!setups.chosen(DeviceKind::Screen, &left, later(40)));
        assert!(setups.chosen(DeviceKind::Speaker, &earbuds, later(40)));
        assert_eq!(
            String::from_utf8(setups.event()).unwrap(),
            r#"{"event":"deviceSetupLoaded","label":"Left + Right","output":"Earbuds"}"#
        );
        assert_eq!(setups.wanted(later(41)).count(), 0, "the user's own choice");

        // Back later, in the other order, from what the settings keep.
        let mut again = Setups::read(Some(&setups.write()));
        assert_eq!(again.known, setups.known);
        again.see(std::slice::from_ref(&own), later(100));
        assert_eq!(again.wanted(later(100)).count(), 0);
        again.see(&[right, left, own], later(200));
        let wanted: Vec<_> = again.wanted(later(209)).collect();
        assert_eq!(wanted, [(DeviceKind::Speaker, "earbuds")]);
        assert_eq!(again.wanted(later(210)).count(), 0);
    }

    #[test]
    fn the_swift_app_s_setups_are_read_and_a_broken_value_is_none() {
        let kept = r#"{"builtin":{"devices":{"camera":{"name":"Cam","uid":"c"}},"label":"Desk"}}"#;
        let setups = Setups::read(Some(kept));
        let setup = &setups.known["builtin"];
        assert_eq!(setup.label, "Desk");
        assert_eq!(
            setup.devices,
            [Some(("c".into(), "Cam".into())), None, None]
        );
        assert!(Setups::read(Some("not json")).known.is_empty());
    }
}
