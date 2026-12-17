# Windows preview hardware acceptance

This preview combines actual Windows display timing with explicit per-display Windows HDR, and mute plus DP/HDMI selection on compatible authenticated Bluetooth devices. It makes no change to Android UI resolution, refresh rate, startup, wireless debugging, or audio drivers. The Windows package alone does not establish that a connected monitor exposes a compatible Bluetooth control path.

Use the matching architecture's **portable** executable from a passing Desktop preview run. Check its SHA-256 against the run's SHA256SUMS.txt. Do not treat a workflow artifact from a draft as a signed release.

1. **Output only:** Compare each identified monitor's active signal, connector, resolution and refresh to Windows Advanced Display. The Redmi previously reported 3840×2160 at about 159.98 Hz over HDMI; don't assume those numbers after replugging or changing settings.
2. **HDR:** Record the starting Windows HDR state and keep access to a second display or Windows Display Settings. Confirm one change on the Redmi, compare Windows' setting to the app's fresh state, and restore the initial state. Verify that the second display was not changed. Mark unavailable/read-only if the modern HDR API or policy does not permit control.
3. **Mute:** Only if the monitor and authenticated companion report a known mute state, start low-volume playback, confirm mute once, verify the output audibly as well as in the app, and restore the initial state. No command retry if readback is ambiguous.
4. **Signal source:** Test last. Connect a known-good source to the destination and keep the monitor remote nearby. Choose one supported DP/HDMI input, confirm once and check the visible picture. A companion reply proves its recorded selection, not that the picture is visible. Use the remote to restore the original source if needed.

Record OS build, monitor firmware, display connector, feature availability, starting state, result and restoration. Native CI and browser fixtures are not substitutes for these checks.

For remote triage, use **Export display diagnostics** after refreshing the Windows display list. The JSON is a point-in-time, read-only snapshot: output indices are only meaningful within that report, timings are rational values (missing values are null), and HDR control availability is not a successful physical write. The report omits device names, paths, adapter identifiers, raw error text and control bindings. Export stays local and does not inspect Bluetooth or contact the monitor.
