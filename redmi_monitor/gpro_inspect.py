"""One explicitly selected paired LAN device; read-only preview CLI.

No discovery, provisioning, persistence, background polling, or device writes.
The token is entered interactively and never present in argv. The device ID
is also prompted locally by default.
"""
from __future__ import annotations
import argparse
import asyncio
from dataclasses import asdict
from datetime import datetime, timezone
import getpass
import ipaddress
import json
import re
import sys
import warnings
from typing import Callable

from .gpro_dashboard import page_scope, project_page
from .gpro_read_evidence import Scope, capture
from .gpro_refresh import MonitorRefresher, RefreshScope
from .gpro_view_state import Page, ViewInputs
from .gprocopilot import AgentAuthenticationError, AgentError, AgentProtocolError, Credentials

_LOCAL_V4 = tuple(ipaddress.ip_network(net) for net in
                  ("10.0.0.0/8","172.16.0.0/12","192.168.0.0/16"))

def paired_lan_address(value: str) -> str:
    try:
        ip = ipaddress.IPv4Address(value)
    except ValueError as exc:
        raise argparse.ArgumentTypeError("enter a literal LAN IPv4 address") from exc
    if not any(ip in net for net in _LOCAL_V4):
        raise argparse.ArgumentTypeError("only a directly selected private LAN address is supported")
    if ip == ipaddress.IPv4Address("10.0.0.0"):
        raise argparse.ArgumentTypeError("enter the paired device address")
    return str(ip)

def port_number(value: str) -> int:
    try:
        number = int(value)
    except ValueError as exc:
        raise argparse.ArgumentTypeError("port must be an integer") from exc
    if not 1 <= number <= 65535:
        raise argparse.ArgumentTypeError("port must be in 1–65535")
    return number

async def inspect_once(host: str, port: int, credentials: Credentials, scope: RefreshScope,
                       make_refresher=MonitorRefresher.for_target, *,
                       page: Page | None = None, evidence: Scope | None = None) -> dict[str, object]:
    host = paired_lan_address(host)
    port = port_number(str(port))
    if page is not None and page_scope(page) is not scope:
        raise ValueError("page and read scope must agree")
    if evidence is not None and (page is not None or page_scope(evidence.value) is not scope):
        raise ValueError("evidence and read scope must agree")
    reader = make_refresher(host,port,credentials)
    try:
        await reader.connect()
        result = await reader.refresh(scope)
        if evidence is not None:
            view = project_page(evidence.value, ViewInputs(connected=True), (scope, result))
            report = capture(evidence, view.values, observed_at=datetime.now(timezone.utc))
            if not any(field.observed is not None for field in report.fields):
                raise ValueError("no allowlisted observation for the selected page")
            return report.to_dict()
        if page is not None:
            view = project_page(page, ViewInputs(connected=True), (scope, result))
            return {"scope": scope.value, "read_only": True, "page": asdict(view)}
        return {"scope":scope.value, "read_only":True,
                "snapshot":asdict(result.snapshot), "unavailable":list(result.unavailable)}
    finally:
        await reader.close()

def hidden_token(prompt: str) -> str:
    with warnings.catch_warnings():
        warnings.simplefilter("error",getpass.GetPassWarning)
        return getpass.getpass(prompt)

def main(argv: list[str] | None = None, *,
         prompt_token: Callable[[str],str] = hidden_token,
         prompt_device_id: Callable[[str],str] = hidden_token,
         make_refresher=MonitorRefresher.for_target) -> int:
    parser=argparse.ArgumentParser(description="Read one deliberately selected, already paired GProCopilot LAN device.")
    parser.add_argument("--host",required=True,type=paired_lan_address,help="paired monitor's private IPv4 address")
    parser.add_argument("--device-id", help="optional pairing ID; omit to enter it in a hidden local prompt")
    parser.add_argument("--port",type=port_number,default=39876)
    select = parser.add_mutually_exclusive_group()
    select.add_argument("--scope", choices=[s.value for s in RefreshScope])
    select.add_argument("--page", choices=["overview", "picture", "audio", "game", "light"],
                        help="present selected values with read-only interface metadata")
    select.add_argument("--evidence", choices=[s.value for s in Scope],
                        help="print only a privacy-minimal v1 report for compare-read")
    args=parser.parse_args(argv)
    page_name = args.page or args.evidence
    scope = page_scope(page_name) if page_name else RefreshScope(args.scope or "overview")
    if scope is None:
        parser.error("page has no monitor read scope")
    try:
        device_id = args.device_id if args.device_id is not None else prompt_device_id("Paired Agent device ID: ")
        if not isinstance(device_id, str) or re.fullmatch(r"[0-9a-f]{32}", device_id) is None:
            raise ValueError("invalid pairing ID format")
        credentials = Credentials(device_id, prompt_token("Paired Agent token: "))
    except (ValueError, OSError, EOFError, getpass.GetPassWarning):
        print("Read-only inspection could not read valid pairing inputs locally.", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        return 130
    try:
        result=asyncio.run(inspect_once(args.host,args.port,credentials,scope,
                                       make_refresher=make_refresher,page=args.page,
                                       evidence=Scope(args.evidence) if args.evidence else None))
    except asyncio.TimeoutError:
        print("Read-only inspection timed out waiting for the selected Agent.", file=sys.stderr)
        return 2
    except AgentAuthenticationError:
        print("Read-only inspection could not verify the selected Agent or pairing.", file=sys.stderr)
        return 2
    except AgentProtocolError:
        print("Read-only inspection received an invalid or unsupported Agent reply.", file=sys.stderr)
        return 2
    except OSError:
        print("Read-only inspection could not use the selected connection.", file=sys.stderr)
        return 2
    except (ValueError, AgentError, EOFError, argparse.ArgumentTypeError):
        print("Read-only inspection did not complete for the selected scope.", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        return 130
    print(json.dumps(result,ensure_ascii=False,sort_keys=True))
    return 0

if __name__ == "__main__":
    raise SystemExit(main())

