"""Pure USB-C option planning from GProCopilot v1.0.6.

Upstream 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d: Core/ControlPipeline.swift,
Core/MonitorCodec.swift, Features/Display/DisplayView.swift,
Features/Shared/ControlOptionCatalog.swift, Infrastructure/Session/MonitorSession.swift,
Infrastructure/Monitor/MonitorHardwareSpec.swift. Copyright (c) 2026 silenceLee (MIT).
No transport, actual write/read, timers, or persistence.
"""
from dataclasses import dataclass
import re
from typing import Literal, Mapping

UsbCField = Literal["transfer", "power"]
TransferOptions = ((3, "视频画质优先"), (4, "外设数据优先"))
PowerOptions = ((5, "90W"), (6, "65W"), (7, "仅数据传输"))
_TRANSFER_KEY = "current_usb_c_type"
_POWER_KEY = "current_usb_power_supply"
_INT = re.compile(r"[+-]?[0-9]+", re.ASCII)


@dataclass(frozen=True)
class UsbCGates:
    connected: bool = False
    preset_busy: bool = False
    usb_c_control: bool = False
    system_settings: bool = False

    @property
    def show_card(self) -> bool:
        return self.usb_c_control

    @property
    def may_write(self) -> bool:
        return self.connected and not self.preset_busy and self.usb_c_control


@dataclass(frozen=True)
class UsbCStatus:
    transfer: int | None = None
    power: int | None = None

    def label(self, field: UsbCField) -> str | None:
        if field == "transfer":
            return dict(TransferOptions).get(self.transfer)
        if field == "power":
            return dict(PowerOptions).get(self.power)
        raise ValueError("unknown USB-C field")


@dataclass(frozen=True)
class UsbCRead:
    command: str = "setting.getBatch"
    namespace: str = "system"
    keys: tuple[str, ...] = (_TRANSFER_KEY, _POWER_KEY)


@dataclass(frozen=True)
class UsbCWrite:
    field: UsbCField
    value: int
    command: str = "usbCSet"
    timeout_seconds: int = 15

    def params(self) -> dict[str, int]:
        if self.field == "transfer":
            return {"usbCType": self.value}
        if self.field == "power":
            return {"usbPowerSupply": self.value}
        raise ValueError("unknown USB-C field")


def plan_read(gates: UsbCGates) -> UsbCRead | None:
    # Source/Display refresh considers systemSettings independently of usbCControl.
    return UsbCRead() if gates.connected and gates.system_settings else None


def _parse_setting(value: str | None) -> int | None:
    if not isinstance(value, str):
        return None
    trimmed = value.strip()
    if not _INT.fullmatch(trimmed):
        return None
    digits = trimmed.lstrip("+-").lstrip("0") or "0"
    if len(digits) > 19:
        return None
    n = int(("-" if trimmed.startswith("-") else "") + digits)
    return n if -(2**63) <= n < 2**63 else None


def decode_readback(raw: Mapping[str, str], *, previous: UsbCStatus = UsbCStatus(),
                    current_transfer: bool = True, current_power: bool = True) -> UsbCStatus:
    """Preserve missing/stale fields; retain unknown numbers without assigning labels."""
    transfer = _parse_setting(raw.get(_TRANSFER_KEY)) if current_transfer else None
    power = _parse_setting(raw.get(_POWER_KEY)) if current_power else None
    return UsbCStatus(transfer if transfer is not None else previous.transfer,
                      power if power is not None else previous.power)


def plan_write(gates: UsbCGates, field: UsbCField, value: int) -> UsbCWrite | None:
    if not gates.may_write:
        return None
    if field == "transfer":
        choices = TransferOptions
    elif field == "power":
        choices = PowerOptions
    else:
        raise ValueError("unknown USB-C field")
    if type(value) is not int or value not in dict(choices):
        raise ValueError("unsupported USB-C setting value")
    return UsbCWrite(field, value)


def after_write(*, success: bool, same_session: bool,
                current_revision: bool = True) -> Literal["ignored", "rollback", "refreshSource"]:
    """An acknowledgement asks for source refresh but is not confirmed readback."""
    if not same_session or not current_revision:
        return "ignored"
    return "refreshSource" if success else "rollback"
