//! What the rule of dfb's modules (#364) asks of a Live set through its
//! script: the track's Gates found and switched, the module told its mute.
//! A mixer that is no Live (#385) switches the Gates of a strip by one word.

use fohmixer_proto::dfb::{DEVICE_ON, GATE, MUTED, param_path};
use fohmixer_proto::layout::is_strip_path;
use serde_json::{Value, json};

use super::super::autotune::PARAMETER_CLASS;
use crate::eq::walk::{DEVICES, Found, GATES, Step, Walk, answered, get, items, refused};
use crate::live::client::LiveHandle;

async fn call(live: &LiveHandle, commands: Vec<Value>) -> Result<Vec<Value>, String> {
    live.call(commands).await.map_err(|e| e.to_string())
}

/// The reads of the gates' parameters, by reference: a path could name
/// another device by now.
pub(super) fn switch_reads(gates: &[Found]) -> Vec<Value> {
    gates
        .iter()
        .map(|gate| json!({"target": {"$ref": gate.id}, "name": "get_prop", "args": {"prop": "parameters"}}))
        .collect()
}

/// The references of their switches, from those reads' answers.
pub(super) fn switches_in(slots: &[Value], gates: usize) -> Result<Vec<String>, String> {
    (0..gates)
        .map(|i| {
            let slot = slots.get(i);
            let parameters = slot.and_then(answered).map(items);
            let parameters = parameters.ok_or_else(|| refused(slot).unwrap_or_default())?;
            parameters
                .iter()
                .find(|p| p.name == DEVICE_ON)
                .map(|p| p.id.to_string())
                .ok_or_else(|| format!("a Gate without {DEVICE_ON}"))
        })
        .collect()
}

/// The first refusal among the answers of `asked` commands.
pub(super) fn all_done(slots: &[Value], asked: usize) -> Result<(), String> {
    (0..asked)
        .find_map(|i| refused(slots.get(i)))
        .map_or(Ok(()), Err)
}

/// The same at a mixer that is no Live: its strips' devices have names, and
/// all Gates of one are switched together.
async fn switch_at_mixer(live: LiveHandle, target: &str, on: bool) -> Result<usize, String> {
    let gates = format!("{target} devices[name={GATE}] parameters[name={DEVICE_ON}]");
    let asks = vec![get(target, DEVICES), set(json!(gates), on)];
    let slots = call(&live, asks).await?;
    all_done(&slots, 2)?;
    let devices = slots[0]["data"].as_array();
    let gate = |device: &&Value| device["name"] == GATE;
    Ok(devices.map_or(0, |all| all.iter().filter(gate).count()))
}

/// Switches every Gate of the track at `target`; how many there are.
pub(super) async fn switch_gates(
    live: LiveHandle,
    target: String,
    on: bool,
) -> Result<usize, String> {
    if is_strip_path(&target) {
        return switch_at_mixer(live, &target, on).await;
    }
    let (mut walk, mut ask) = Walk::seeking(GATES, &target);
    let gates = loop {
        match walk.answer(&call(&live, ask).await?) {
            Step::Read(next) => ask = next,
            Step::Done(gates) => break gates,
            Step::Failed(why) => return Err(why),
        }
    };
    if gates.is_empty() {
        return Ok(0);
    }
    let switches = switches_in(&call(&live, switch_reads(&gates)).await?, gates.len())?;
    let writes = switches
        .iter()
        .map(|id| set(json!({"$ref": id, "class": PARAMETER_CLASS}), on))
        .collect();
    all_done(&call(&live, writes).await?, switches.len())?;
    Ok(switches.len())
}

/// Tells the module on the track at `target` that nothing of it is heard.
pub(super) async fn tell_muted(
    live: LiveHandle,
    target: String,
    muted: bool,
) -> Result<usize, String> {
    let write = set(json!(format!("{target} {}", param_path(MUTED))), muted);
    all_done(&call(&live, vec![write]).await?, 1).map(|()| 1)
}

/// A parameter switched.
fn set(target: Value, on: bool) -> Value {
    let value = f64::from(u8::from(on));
    json!({"target": target, "name": "set_prop", "args": {"prop": "value", "value": value}})
}
