# ruff: noqa: N999 - Live's own module name
"""SimLive: a fake of Ableton Live's embedded ``Live`` Python module.

It models the part of the Live Object Model (LOM) that FohMixer and its tests
use, shaped like the real module:

- classes live in submodules (``Live.Track.Track``, ``Live.Base.Timer``, ...);
- lists are ``Live.Base`` vectors, enums are Boost-like ``int`` subclasses
  with ``names`` / ``values`` dicts;
- every observable property has ``add_<p>_listener``, ``remove_<p>_listener``
  and ``<p>_has_listener``; listeners run synchronously, and a change made
  while a notification runs raises ``RuntimeError`` (Live's rule);
- a deleted object compares equal to ``None`` and raises on access.

Names starting with ``_sim`` are test helpers; they are not part of the LOM.
``Live.Base.Timer`` runs on the ``main_thread.MainThread`` installed as
``_sim_main_thread``; with none installed a timer is inert.
"""

import itertools
import math
import struct
import sys
import types

_ptr_seq = itertools.count(0x7F3A00001000, 0x40)
_notify_depth = 0
_sim_main_thread = None

NOTIFICATION_ERROR = (
    "Changes cannot be triggered by notifications. You will need to defer your response."
)
_SIGNATURE_ERROR = "Python argument types did not match C++ signature"


def _submodule(name):
    module = types.ModuleType(f"Live.{name}")
    sys.modules[module.__name__] = module
    return module


Base = _submodule("Base")
Application = _submodule("Application")
Song = _submodule("Song")
Track = _submodule("Track")
MixerDevice = _submodule("MixerDevice")
DeviceParameter = _submodule("DeviceParameter")
Device = _submodule("Device")
RackDevice = _submodule("RackDevice")
PluginDevice = _submodule("PluginDevice")
Chain = _submodule("Chain")
ChainMixerDevice = _submodule("ChainMixerDevice")
Clip = _submodule("Clip")
ClipSlot = _submodule("ClipSlot")


def _export(module, cls, name):
    cls.__name__ = name
    cls.__qualname__ = name
    cls.__module__ = module.__name__
    setattr(module, name, cls)
    return cls


def _guard():
    if _notify_depth:
        raise RuntimeError(NOTIFICATION_ERROR)


# --- enums and vectors -----------------------------------------------------------------


def _enum(module, qualname, members):
    """A Boost.Python-like enum: an ``int`` subclass with ``names`` and ``values``."""
    cls = type(qualname.rsplit(".", 1)[-1], (int,), {"names": {}, "values": {}})
    cls.__module__ = module.__name__
    cls.__qualname__ = qualname
    for name, value in members.items():
        member = int.__new__(cls, value)
        member.name = name
        cls.names[name] = member
        cls.values[value] = member
        setattr(cls, name, member)
    cls.__repr__ = lambda self: f"{module.__name__}.{qualname}.{self.name}"
    cls.__str__ = lambda self: str(int(self))
    return cls


class _Vector:
    """A read-only LOM list (``Live.Base.Vector``): indexable, iterable, sized."""

    __slots__ = ("_items",)

    def __init__(self, items=()):
        self._items = tuple(items)

    def __len__(self):
        return len(self._items)

    def __getitem__(self, index):
        return self._items[index]

    def __iter__(self):
        return iter(self._items)

    def __contains__(self, item):
        return item in self._items

    def __eq__(self, other):
        if isinstance(other, _Vector):
            return self._items == other._items
        if isinstance(other, (tuple, list)):
            return self._items == tuple(other)
        return NotImplemented

    __hash__ = None

    def __repr__(self):
        return f"{type(self).__name__}({list(self._items)!r})"


class _StringVector(_Vector):
    __slots__ = ()


class _TimeableValueVector(_Vector):
    """A device's ``parameters``: real Live answers it as
    ``<Device.ATimeableValueVector object at ...>`` (read on the PC, #140),
    a vector class of the module ``Device``, not ``Base``."""

    __slots__ = ()


_export(Base, _Vector, "Vector")
_export(Base, _StringVector, "StringVector")
_export(Device, _TimeableValueVector, "ATimeableValueVector")
# Live's vector classes report the module "Base", not "Live.Base": repr of
# song.tracks on the PC is "<Base.Vector object at ...>" (#58); a device's
# parameters report "Device" (#140).
_Vector.__module__ = "Base"
_StringVector.__module__ = "Base"
_TimeableValueVector.__module__ = "Device"


# --- timer -------------------------------------------------------------------------------


class _Timer:
    """``Live.Base.Timer``: calls ``callback`` every ``interval`` ms on Live's main thread."""

    def __init__(self, callback=None, interval=1, repeat=False, start=False):
        self.callback = callback
        self.interval = interval
        self.repeat = repeat
        self.running = False
        if start:
            self.start()

    def start(self):
        self.running = True
        if _sim_main_thread is not None:
            _sim_main_thread._add_timer(self)

    def stop(self):
        self.running = False
        if _sim_main_thread is not None:
            _sim_main_thread._remove_timer(self)


_export(Base, _Timer, "Timer")


# --- object and property machinery ---------------------------------------------------


class _Prop:
    """A LOM property backed by ``obj._v[name]``; observable ones get the listener API."""

    def __init__(self, *, readonly=False, observable=True, coerce=None):
        self.readonly = readonly
        self.observable = observable
        self.coerce = coerce
        self.name = None

    def __set_name__(self, owner, name):
        self.name = name

    def __get__(self, obj, owner=None):
        if obj is None:
            return self
        return obj._v[self.name]

    def __set__(self, obj, value):
        # Every set through Live's setter counts, refused or not (#140 PR 2a
        # review M6: the hub tests prove "nothing written" by count).
        obj._sets[self.name] = obj._sets.get(self.name, 0) + 1
        if self.readonly:
            raise AttributeError(f"can't set attribute '{self.name}'")
        _guard()
        if self.coerce is not None:
            value = self.coerce(obj, value)
        obj._sim_set(self.name, value)


def _install_listener_api(cls, prop):
    def add(self, listener):
        listeners = self._listeners.setdefault(prop, [])
        if listener in listeners:
            raise RuntimeError("Listener already connected")
        listeners.append(listener)

    def remove(self, listener):
        listeners = self._listeners.get(prop, [])
        if listener not in listeners:
            raise RuntimeError("Listener not connected")
        listeners.remove(listener)

    def has(self, listener):
        return listener in self._listeners.get(prop, ())

    add.__name__ = f"add_{prop}_listener"
    remove.__name__ = f"remove_{prop}_listener"
    has.__name__ = f"{prop}_has_listener"
    setattr(cls, add.__name__, add)
    setattr(cls, remove.__name__, remove)
    setattr(cls, has.__name__, has)


class _LiveObject:
    """Base of every LOM object: pointer, values, listeners, deletion."""

    _listened = ()

    def __init_subclass__(cls, **kwargs):
        super().__init_subclass__(**kwargs)
        for name, attr in list(cls.__dict__.items()):
            if isinstance(attr, _Prop) and attr.observable:
                _install_listener_api(cls, name)
        for name in cls.__dict__.get("_listened", ()):
            _install_listener_api(cls, name)

    def __init__(self):
        object.__setattr__(self, "_deleted", False)
        object.__setattr__(self, "_live_ptr", next(_ptr_seq))
        self._v = {}
        self._listeners = {}
        self._sets = {}

    def __getattribute__(self, name):
        if name[:1] != "_" and object.__getattribute__(self, "_deleted"):
            raise RuntimeError(f"{type(self).__name__} has been deleted")
        return object.__getattribute__(self, name)

    def __setattr__(self, name, value):
        if name[:1] != "_" and not hasattr(getattr(type(self), name, None), "__set__"):
            raise AttributeError(f"'{type(self).__name__}' object has no attribute '{name}'")
        object.__setattr__(self, name, value)

    def __eq__(self, other):
        if other is None:
            return self._deleted
        return self is other

    __hash__ = object.__hash__

    def __repr__(self):
        return f"<{type(self).__module__}.{type(self).__name__} {self._live_ptr:#x}>"

    # --- sim helpers (not LOM) ---

    def _sim_set(self, name, value):
        """Set a value as Live itself would (also read-only ones) and notify."""
        if name in self._v and self._v[name] == value:
            return
        self._v[name] = value
        self._fire(name)

    def _fire(self, prop):
        global _notify_depth
        listeners = list(self._listeners.get(prop, ()))
        if not listeners:
            return
        _notify_depth += 1
        try:
            for listener in listeners:
                listener()
        finally:
            _notify_depth -= 1

    def _sim_listener_count(self, prop):
        return len(self._listeners.get(prop, ()))

    def _sim_set_count(self, prop):
        """How many sets of ``prop`` came through Live's setter (the LOM's
        ``obj.prop = value``: a script's ``set_prop``, a host line), refused
        ones too; SimLive's own changes (``_sim_set``) never count."""
        return self._sets.get(prop, 0)

    def _sim_children(self):
        return []

    def _sim_delete(self):
        for child in self._sim_children():
            child._sim_delete()
        self._listeners.clear()
        object.__setattr__(self, "_deleted", True)


def _bool(obj, value):
    if isinstance(value, bool):
        return value
    if isinstance(value, (int, float)):
        return bool(value)
    raise TypeError(_SIGNATURE_ERROR)


def _int(obj, value):
    if isinstance(value, int) and not isinstance(value, bool):
        return value
    raise TypeError(_SIGNATURE_ERROR)


def _str(obj, value):
    if isinstance(value, str):
        return value
    raise TypeError(_SIGNATURE_ERROR)


def _float(value):
    if isinstance(value, (int, float)):
        return float(value)
    raise TypeError(_SIGNATURE_ERROR)


# --- DeviceParameter -------------------------------------------------------------------

_AutomationState = _enum(
    DeviceParameter, "AutomationState", {"none": 0, "playing": 1, "overridden": 2}
)
_ParameterState = _enum(
    DeviceParameter, "ParameterState", {"enabled": 0, "irrelevant": 1, "disabled": 2}
)
DeviceParameter.AutomationState = _AutomationState
DeviceParameter.ParameterState = _ParameterState


def volume_to_db(value):
    """SimLive's volume law (the TouchOSC ``value2db`` curve); -70 dB or less is -inf."""
    if value >= 0.4:
        return 40.0 * value - 34.0
    if value >= 0.15:
        return -((399.751894 * value - 201.871345) ** 2 + 12630.61132) / 799.503788
    return 118.426374 * value ** (5567 / 7504) - 70.0


def _live_number(value):
    """A number as Live writes a dB value: 3 significant digits, at most 3
    decimals, and 0 as ``0.00`` ("-0.811", "-6.00", "-14.0", "12.3").

    From the one string captured on the real Live (#9: "-0.811 dB") and
    Live's three-significant-digit display elsewhere; to be checked against
    more captured strings (S2 design note §5.3).
    """
    for decimals in (3, 2, 1, 0):
        text = f"{value:.{decimals}f}"
        digits = len(text.lstrip("-").replace(".", "").lstrip("0"))
        if digits <= 3 or decimals == 0:
            break
    if float(text) == 0.0:
        return "0.00"
    return text


def _db_text(db):
    if db <= -70.0 or math.isinf(db):
        return "-inf dB"
    return f"{_live_number(db)} dB"


def _format(kind, value, items):
    if kind == "volume":
        return _db_text(volume_to_db(value))
    if kind == "pan":
        amount = round(abs(value) * 50)
        if amount == 0:
            return "C"
        return f"{amount}{'L' if value < 0 else 'R'}"
    if kind == "items":
        index = round(value)
        return items[index] if 0 <= index < len(items) else str(index)
    if kind == "db":
        return f"{_live_number(value)} dB"
    if kind == "hz":
        if value >= 1000.0:
            return f"{value / 1000.0:.2f} kHz"
        return f"{value:.0f} Hz"
    if kind == "percent":
        return f"{value:.0f} %"
    if kind == "int":
        return str(round(value))
    # A plug-in's setting that counts to 16: Live holds it between 0 and 1
    # (#364, the PC: number 1 is 0.0625 and "1").
    if kind == "of_16":
        return str(round(value * 16))
    return f"{value:.2f}"


PARAMETER_DISABLED = "Value cannot be set, the parameter is disabled"


def _float32(value):
    """``value`` as a float32 holds it (Live keeps a parameter's value so:
    the PC read 2/11 written to a slot back as 0.1818181872367859)."""
    return struct.unpack("<f", struct.pack("<f", value))[0]


def _param_value(param, value):
    # A parameter a Max map holds (#140 spike part 1: `is_enabled` false,
    # `state` disabled): Live refuses every LOM write with this text.
    if not param._v["is_enabled"]:
        raise RuntimeError(PARAMETER_DISABLED)
    value = _float(value)
    if not param._v["min"] <= value <= param._v["max"]:
        raise RuntimeError("Invalid value")
    # A plug-in's parameter keeps what is written as a float32 (#140 PR 2b,
    # the PC's AudioGridder slots); the others keep the float as written,
    # which SimLive's older tests pin exactly.
    return _float32(value) if param._float32 else value


class _DeviceParameterClass(_LiveObject):
    name = _Prop(readonly=True)
    original_name = _Prop(readonly=True, observable=False)
    value = _Prop(coerce=_param_value)
    min = _Prop(readonly=True, observable=False)
    max = _Prop(readonly=True, observable=False)
    is_quantized = _Prop(readonly=True, observable=False)
    default_value = _Prop(readonly=True, observable=False)
    is_enabled = _Prop(readonly=True, observable=False)
    automation_state = _Prop(readonly=True)
    state = _Prop(readonly=True)
    # The device (or mixer) the parameter belongs to, as Live's LOM names
    # it (#140 PR 3a: the script's DRY writes take only a rack's macro);
    # set by its owner (``_own``), none for a parameter of no device.
    canonical_parent = _Prop(readonly=True, observable=False)

    def __init__(self, name, value=0.0, lo=0.0, hi=1.0, display="plain", items=()):
        super().__init__()
        self._display = display
        self._items = tuple(items)
        self._float32 = False
        quantized = display == "items"
        if quantized:
            lo, hi = 0.0, float(len(self._items) - 1)
        self._v.update(
            canonical_parent=None,
            name=name,
            original_name=name,
            value=float(value),
            min=float(lo),
            max=float(hi),
            is_quantized=quantized,
            default_value=float(value),
            is_enabled=True,
            automation_state=_AutomationState.none,
            state=_ParameterState.enabled,
        )

    @property
    def value_items(self):
        return _StringVector(self._items)

    def __str__(self):
        if self._deleted:
            raise RuntimeError("DeviceParameter has been deleted")
        return _format(self._display, self._v["value"], self._items)

    def str_for_value(self, value):
        return _format(self._display, _float(value), self._items)

    def re_enable_automation(self):
        _guard()
        if self._v["automation_state"] == _AutomationState.overridden:
            self._sim_set("automation_state", _AutomationState.playing)

    def _sim_enable(self, on):
        """Free the parameter (``on``) or hold it as a Max map does (#140):
        ``is_enabled`` and ``state`` follow; a held one refuses writes."""
        self._v["is_enabled"] = bool(on)
        self._sim_set("state", _ParameterState.enabled if on else _ParameterState.disabled)


_export(DeviceParameter, _DeviceParameterClass, "DeviceParameter")


def _on_off(name, on=True):
    return _DeviceParameterClass(
        name, value=1.0 if on else 0.0, display="items", items=("Off", "On")
    )


def _own(owner, params):
    """``owner`` is each parameter's ``canonical_parent`` (#140 PR 3a)."""
    for param in params:
        param._v["canonical_parent"] = owner


# --- mixers ----------------------------------------------------------------------------


class _MixerDeviceClass(_LiveObject):
    volume = _Prop(readonly=True, observable=False)
    panning = _Prop(readonly=True, observable=False)
    track_activator = _Prop(readonly=True, observable=False)
    _listened = ("sends",)

    def __init__(self, volume=0.85, panning=0.0, sends=()):
        super().__init__()
        self._v.update(
            volume=_DeviceParameterClass("Track Volume", volume, 0.0, 1.0, "volume"),
            panning=_DeviceParameterClass("Track Panning", panning, -1.0, 1.0, "pan"),
            track_activator=_on_off("Speaker On"),
        )
        self._sends = [
            _DeviceParameterClass(name, value, 0.0, 1.0, "volume") for name, value in sends
        ]
        _own(self, self._sim_children())

    @property
    def sends(self):
        return _Vector(self._sends)

    def _sim_children(self):
        return [self._v["volume"], self._v["panning"], self._v["track_activator"], *self._sends]


_export(MixerDevice, _MixerDeviceClass, "MixerDevice")


class _ChainMixerDeviceClass(_LiveObject):
    volume = _Prop(readonly=True, observable=False)
    panning = _Prop(readonly=True, observable=False)
    chain_activator = _Prop(readonly=True, observable=False)
    _listened = ("sends",)

    def __init__(self, volume=0.85, panning=0.0):
        super().__init__()
        self._v.update(
            volume=_DeviceParameterClass("Chain Volume", volume, 0.0, 1.0, "volume"),
            panning=_DeviceParameterClass("Chain Pan", panning, -1.0, 1.0, "pan"),
            chain_activator=_on_off("Chain Activator"),
        )
        _own(self, self._sim_children())

    @property
    def sends(self):
        return _Vector(())

    def _sim_children(self):
        return [self._v["volume"], self._v["panning"], self._v["chain_activator"]]


_export(ChainMixerDevice, _ChainMixerDeviceClass, "ChainMixerDevice")


# --- devices and chains ----------------------------------------------------------------

_DeviceType = _enum(
    Device, "DeviceType", {"undefined": 0, "instrument": 1, "audio_effect": 2, "midi_effect": 4}
)
Device.DeviceType = _DeviceType


class _DeviceClass(_LiveObject):
    name = _Prop(coerce=_str)
    class_name = _Prop(readonly=True, observable=False)
    class_display_name = _Prop(readonly=True, observable=False)
    type = _Prop(readonly=True, observable=False)
    is_active = _Prop(readonly=True)
    can_have_chains = _Prop(readonly=True, observable=False)
    can_have_drum_pads = _Prop(readonly=True, observable=False)
    _listened = ("parameters",)

    def __init__(self, name, class_name, parameters=(), display_name=None):
        super().__init__()
        self._v.update(
            name=name,
            class_name=class_name,
            class_display_name=display_name or class_name,
            type=_DeviceType.audio_effect,
            is_active=True,
            can_have_chains=False,
            can_have_drum_pads=False,
        )
        self._parameters = [_on_off("Device On"), *parameters]
        _own(self, self._parameters)

    @property
    def parameters(self):
        return _TimeableValueVector(self._parameters)

    def _sim_children(self):
        return list(self._parameters)


_export(Device, _DeviceClass, "Device")


class _ChainClass(_LiveObject):
    name = _Prop(coerce=_str)
    color = _Prop(coerce=_int)
    mute = _Prop(coerce=_bool)
    solo = _Prop(coerce=_bool)
    mixer_device = _Prop(readonly=True, observable=False)
    _listened = ("devices",)

    def __init__(self, name, devices=()):
        super().__init__()
        self._v.update(
            name=name, color=0x8C8C8C, mute=False, solo=False, mixer_device=_ChainMixerDeviceClass()
        )
        self._devices = list(devices)

    @property
    def devices(self):
        return _Vector(self._devices)

    def delete_device(self, index):
        _guard()
        _delete_from(self, self._devices, index, "devices")

    def _sim_children(self):
        return [self._v["mixer_device"], *self._devices]


_export(Chain, _ChainClass, "Chain")


class _RackDeviceClass(_DeviceClass):
    _listened = ("chains", "return_chains")

    def __init__(self, name, class_name, chains=(), parameters=(), macros=()):
        # A fixture's ``macros`` start Macro 1, 2, ... at their values (#140
        # PR 3b: a PA rack stands on DRY at 127); every other macro at 0.
        starts = list(macros) + [0.0] * (8 - len(macros))
        macros = [
            _DeviceParameterClass(f"Macro {i}", starts[i - 1], 0.0, 127.0, "int")
            for i in range(1, 9)
        ]
        selector = _DeviceParameterClass("Chain Selector", 0.0, 0.0, 127.0, "int")
        super().__init__(name, class_name, [*macros, selector, *parameters])
        self._v["can_have_chains"] = True
        self._chains = list(chains)

    @property
    def chains(self):
        return _Vector(self._chains)

    @property
    def return_chains(self):
        return _Vector(())

    def _sim_children(self):
        return [*self._parameters, *self._chains]


_export(RackDevice, _RackDeviceClass, "RackDevice")


class _PluginDeviceClass(_DeviceClass):
    """A plug-in (#71): ``class_display_name`` is the plug-in's product name
    (it holds when the device is renamed), ``is_editor_open`` opens and closes
    its editor (get, set and observe, as Live 12.4.3+ on the PC). SimLive
    opens no window: the hub's simulated window backend stands in for it."""

    is_editor_open = _Prop(coerce=_bool)

    def __init__(self, name, product, parameters=()):
        super().__init__(name, "PluginDevice", parameters, display_name=product)
        self._v["is_editor_open"] = False
        # Its parameters keep a written value as Live's float32 (#140 PR 2b).
        for param in parameters:
            param._float32 = True


_export(PluginDevice, _PluginDeviceClass, "PluginDevice")


def _delete_from(owner, items, index, prop):
    if not isinstance(index, int) or not 0 <= index < len(items):
        raise IndexError("Index out of range")
    victim = items.pop(index)
    victim._sim_delete()
    owner._fire(prop)


# --- tracks ----------------------------------------------------------------------------

# The Session view's slots (#299) use the names above.
from . import _session  # noqa: E402

_MonitoringStates = _enum(Track, "Track.monitoring_states", {"IN": 0, "AUTO": 1, "OFF": 2})


def _monitoring(track, value):
    valid = isinstance(value, int) and not isinstance(value, bool)
    if valid and int(value) in _MonitoringStates.values:
        return _MonitoringStates.values[int(value)]
    raise TypeError(_SIGNATURE_ERROR)


def _routing(name):
    """An input's box takes one of Live's own routing objects, nothing else."""

    def coerce(_obj, value):
        if type(value).__name__ != name:
            raise TypeError(_SIGNATURE_ERROR)
        return value

    return coerce


def _arm(obj, value):
    if not obj._v["can_be_armed"]:
        raise RuntimeError("Track cannot be armed")
    return _bool(obj, value)


class _RoutingTypeClass(_LiveObject):
    """A track's output routing type (#267): what Live shows in the output
    menu's first box (``Main``, ``Ext. Out``, a group or track name,
    ``Sends Only``), read as ``display_name``; the input menu's first box
    (``No Input``, ``Ext. In``, a track's name) is one too."""

    display_name = _Prop(readonly=True, observable=False)

    def __init__(self, display_name):
        super().__init__()
        self._v["display_name"] = display_name


class _RoutingChannelClass(_LiveObject):
    """A track's output routing channel (#267): the second box (``3/4``
    of an external output, empty for a track), read as ``display_name``."""

    display_name = _Prop(readonly=True, observable=False)

    def __init__(self, display_name):
        super().__init__()
        self._v["display_name"] = display_name


_export(Track, _RoutingTypeClass, "RoutingType")
_export(Track, _RoutingChannelClass, "RoutingChannel")


class _TrackClass(_session.SessionTrack, _LiveObject):
    name = _Prop(coerce=_str)
    color = _Prop(coerce=_int)
    mute = _Prop(coerce=_bool)
    solo = _Prop(coerce=_bool)
    # arm (#151 Task 13): the hub follows it on a LUFS input point (Live
    # meters an armed track's input), and on every armable track for the
    # recording watch (#172). Only `can_be_armed` tracks take a write: Live
    # has no arm on a group, a return or the main track.
    arm = _Prop(coerce=_arm)
    can_be_armed = _Prop(readonly=True, observable=False)
    current_monitoring_state = _Prop(coerce=_monitoring)
    output_meter_left = _Prop(readonly=True)
    output_meter_right = _Prop(readonly=True)
    output_meter_level = _Prop(readonly=True)
    is_foldable = _Prop(readonly=True, observable=False)
    is_grouped = _Prop(readonly=True, observable=False)
    group_track = _Prop(readonly=True, observable=False)
    mixer_device = _Prop(readonly=True, observable=False)
    # The output routing (#267, the stream proof reads it): objects with a
    # `display_name`, as Live's RoutingType / RoutingChannel. Live can set
    # and listen to them; nothing in fohmixer does, so SimLive keeps them
    # read only (a fixture's `output` sets them).
    output_routing_type = _Prop(readonly=True, observable=False)
    output_routing_channel = _Prop(readonly=True, observable=False)
    # The input routing type (#267: the proof reads the stream track's): a
    # fixture's `input` sets it. A new audio track's is `Ext. In` in Live; a
    # group takes no input (`No Input`). It and the second box of the input
    # menu (#299) take another track's own object and tell their listeners,
    # as Live does (tried on the PC, #374).
    input_routing_type = _Prop(coerce=_routing("RoutingType"))
    input_routing_channel = _Prop(coerce=_routing("RoutingChannel"))
    # The Session view (#299, ``_session.py``).
    playing_slot_index = _Prop(readonly=True)
    fired_slot_index = _Prop(readonly=True)
    # Not fold_state: Live answers add_listener on it with "not observable"
    # (read on the PC, #58); a fold shows in Song.visible_tracks.
    # arrangement_clips (#140): observable on the PC's Live 12.4.6.
    _listened = ("devices", "arrangement_clips")

    def __init__(self, song, name, *, foldable=False, group=None, mixer=None, color=0x5480E4):
        super().__init__()
        self._song = song
        self._devices = []
        self._arrangement_clips = []
        self._v.update(
            name=name,
            color=color,
            mute=False,
            solo=False,
            arm=False,
            can_be_armed=not foldable,
            fold_state=0,
            current_monitoring_state=_MonitoringStates.AUTO,
            output_meter_left=0.0,
            output_meter_right=0.0,
            output_meter_level=0.0,
            is_foldable=foldable,
            is_grouped=group is not None,
            group_track=group,
            mixer_device=mixer or _MixerDeviceClass(),
            output_routing_type=_RoutingTypeClass("Group" if group is not None else "Main"),
            output_routing_channel=_RoutingChannelClass(""),
            input_routing_type=_RoutingTypeClass("No Input" if foldable else "Ext. In"),
            input_routing_channel=_RoutingChannelClass(""),
        )
        self._sim_slots(song._scene_count if song is not None else 0)

    @property
    def fold_state(self):
        return self._v["fold_state"]

    @fold_state.setter
    def fold_state(self, value):
        _guard()
        if not self._v["is_foldable"]:
            raise RuntimeError("Track cannot be folded")
        value = int(_bool(self, value))
        if value != self._v["fold_state"]:
            self._v["fold_state"] = value
            self._fire("fold_state")
            if self._song is not None:
                self._song._fire("visible_tracks")

    @property
    def devices(self):
        return _Vector(self._devices)

    @property
    def arrangement_clips(self):
        return _Vector(self._arrangement_clips)

    @property
    def is_visible(self):
        return self._sim_visible()

    def delete_device(self, index):
        _guard()
        _delete_from(self, self._devices, index, "devices")

    def _sim_visible(self):
        group = self._v["group_track"]
        while group is not None:
            if group._v["fold_state"]:
                return False
            group = group._v["group_track"]
        return True

    def _sim_set_meter(self, left, right=None):
        """Simulate Live's meters: set left/right (and level = max) and notify."""
        right = left if right is None else right
        self._sim_set("output_meter_left", float(left))
        self._sim_set("output_meter_right", float(right))
        self._sim_set("output_meter_level", float(max(left, right)))

    def _sim_children(self):
        return [
            self._v["mixer_device"],
            *self._devices,
            *self._arrangement_clips,
            *self._clip_slots,
        ]


_TrackClass.monitoring_states = _MonitoringStates
_export(Track, _TrackClass, "Track")


# --- song and application ---------------------------------------------------------------


def _tempo(song, value):
    value = _float(value)
    if not 20.0 <= value <= 999.0:
        raise RuntimeError("Invalid value")
    return value


def _song_time(song, value):
    return _float(value)


def _root_note(song, value):
    """Live's bar's key (#140, spec A.5): an index on Live's scale, C = 0 to
    B = 11; anything else is refused."""
    if isinstance(value, int) and not isinstance(value, bool) and 0 <= value <= 11:
        return value
    raise RuntimeError("Invalid value")


class _SongClass(_LiveObject):
    is_playing = _Prop(coerce=_bool)
    # record_mode (#172): Live's arrangement record button, the recording
    # watch's second input.
    record_mode = _Prop(coerce=_bool)
    tempo = _Prop(coerce=_tempo)
    name = _Prop(readonly=True, observable=False)
    # #140 PR 2: the playhead (beats; a set is a jump, the host's song clock
    # moves it while playing) and Live's bar's key and scale.
    current_song_time = _Prop(coerce=_song_time)
    # #304: the start marker (Live's `start_playing` begins there; SimLive's
    # leaves the playhead where it is) and the end of the set's last clip,
    # automation or locator.
    start_time = _Prop(coerce=_song_time)
    last_event_time = _Prop(readonly=True, observable=False)
    # The open set's file, "" while it was never saved.
    file_path = _Prop(readonly=True, observable=False)
    root_note = _Prop(coerce=_root_note)
    scale_name = _Prop(coerce=_str)
    # #220: the time signature (claps from the surface are 4/4 only).
    signature_numerator = _Prop(coerce=_int)
    signature_denominator = _Prop(coerce=_int)
    # #299: the set's launch quantization, and whether a track left the
    # arrangement for a Session clip (set false: every Session clip ends).
    clip_trigger_quantization = _Prop(coerce=_session.quantization)
    back_to_arranger = _Prop(coerce=_bool)
    # cue_points (#140): observable on the PC's Live 12.4.6, kept in time
    # order as Live keeps it.
    _listened = ("tracks", "return_tracks", "visible_tracks", "cue_points")

    def __init__(self, name=""):
        super().__init__()
        self._v.update(
            is_playing=False,
            record_mode=False,
            tempo=120.0,
            name=name,
            current_song_time=0.0,
            start_time=0.0,
            last_event_time=0.0,
            file_path="",
            root_note=0,
            scale_name="Major",
            signature_numerator=4,
            signature_denominator=4,
            clip_trigger_quantization=Song.Quantization.q_bar,
            back_to_arranger=False,
        )
        self._scene_count = 0
        self._tracks = []
        self._returns = []
        self._master = None
        self._cue_points = []
        self._sim_jumps = []

    @property
    def tracks(self):
        return _Vector(self._tracks)

    @property
    def return_tracks(self):
        return _Vector(self._returns)

    @property
    def master_track(self):
        return self._master

    @property
    def cue_points(self):
        return _Vector(self._cue_points)

    @property
    def visible_tracks(self):
        return _Vector([t for t in self._tracks if t._sim_visible()])

    def start_playing(self):
        self.is_playing = True

    def stop_playing(self):
        self.is_playing = False

    def continue_playing(self):
        self.is_playing = True

    def _sim_set(self, name, value):
        # The Session clips follow the transport and Back to Arrangement
        # before their listeners hear of it (#299).
        if name == "is_playing" and value != self._v[name]:
            for track in self._tracks:
                track._sim_transport(value)
        if name == "back_to_arranger" and not value:
            for track in self._tracks:
                track._waiting = None
                track._sim_set("fired_slot_index", _session.NONE)
                track._sim_end(_session.STOPPED)
        super()._sim_set(name, value)

    def _sim_play(self, beats):
        """The transport ran on by ``beats``: the playhead and every Session
        clip move, a launch waiting for its grid line begins."""
        self._sim_set("current_song_time", self._v["current_song_time"] + beats)
        for track in self._tracks:
            track._sim_advance(beats)

    def delete_track(self, index):
        _guard()
        if not isinstance(index, int) or not 0 <= index < len(self._tracks):
            raise IndexError("Index out of range")
        victim = self._tracks[index]
        doomed = [victim]
        for track in self._tracks:
            group = track._v["group_track"]
            while group is not None:
                if group is victim:
                    doomed.append(track)
                    break
                group = group._v["group_track"]
        self._tracks = [t for t in self._tracks if not any(t is d for d in doomed)]
        for track in doomed:
            track._sim_delete()
        self._fire("tracks")
        self._fire("visible_tracks")

    def _sim_sort_cue_points(self):
        """Keep the cue points in time order (stable), as Live does."""
        self._cue_points.sort(key=lambda cue: cue._v["time"])

    def _sim_children(self):
        return [*self._tracks, *self._returns, self._master, *self._cue_points]


_export(Song, _SongClass, "Song")


class _CuePointClass(_LiveObject):
    """A locator (#140): its ``name`` and ``time`` (beats) are observable, as
    on the PC's Live 12.4.6; ``jump`` moves the song there (SimLive records
    the jump in ``song._sim_jumps``)."""

    name = _Prop(coerce=_str)
    time = _Prop(readonly=True)

    def __init__(self, song, name, time):
        super().__init__()
        self._song = song
        self._v.update(name=name, time=_float(time))

    def jump(self):
        self._song._sim_jumps.append(self._v["time"])


_export(Song, _CuePointClass, "CuePoint")


class _ClipClass(_LiveObject):
    """An arrangement clip (#140): ``name``, ``start_time`` and ``end_time``
    (beats) are observable, as on the PC. A MIDI clip (the Sections track's
    are) unless it has a ``file``: the audio file it plays (#299)."""

    name = _Prop(coerce=_str)
    start_time = _Prop(readonly=True)
    end_time = _Prop(readonly=True)
    is_midi_clip = _Prop(readonly=True, observable=False)
    is_audio_clip = _Prop(readonly=True, observable=False)
    # #220: Live's "deactivated" clip (the Claps track's clips are switched
    # on where the band claps).
    muted = _Prop(coerce=_bool)

    def __init__(self, name, start_time, end_time, muted=False, file=None):
        super().__init__()
        self._v.update(
            name=name,
            start_time=_float(start_time),
            end_time=_float(end_time),
            is_midi_clip=file is None,
            is_audio_clip=file is not None,
            file_path=file,
            muted=bool(muted),
        )

    @property
    def file_path(self):
        if self._v["file_path"] is None:
            raise RuntimeError("Only audio clips have a file path")
        return self._v["file_path"]


_export(Clip, _ClipClass, "Clip")


class _ApplicationClass(_LiveObject):
    def __init__(self):
        super().__init__()
        self._version = (12, 2, 5)
        self._document = None

    def get_major_version(self):
        return self._version[0]

    def get_minor_version(self):
        return self._version[1]

    def get_bugfix_version(self):
        return self._version[2]

    def get_document(self):
        return self._document

    def _sim_configure(self, document, version):
        self._document = document
        self._version = tuple(version)


_export(Application, _ApplicationClass, "Application")
_application = _ApplicationClass()


def _get_application():
    return _application


Application.get_application = _get_application
