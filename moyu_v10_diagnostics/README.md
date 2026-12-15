# MoYu V10 AI Bluetooth diagnostics

This Windows script checks whether the computer can discover, connect to, and subscribe to notifications from `WCU_MY32_7170` at `CF:30:16:01:71:70`. It runs locally and requires no MoYu account.

## Run on Windows with uv

From the repository root, run the diagnostic in PowerShell. uv manages the project's `.venv` and installs its dependencies as needed. [uv project commands](https://docs.astral.sh/uv/concepts/projects/run/)

```powershell
uv --directory .\moyu_v10_diagnostics run main.py
```

To use Python 3.12 explicitly and check discovery only, run the following command.

```powershell
uv --directory .\moyu_v10_diagnostics run --python 3.12 main.py --scan-only
```

Disconnect the cube in nRF Connect or any other app, then turn a face to wake it just before running the script. Turn a few faces again when it says `Subscribed`. The defaults are up to 10 seconds for scanning and 30 seconds for listening. Use `--scan-only` to stop after finding the cube, `--scan-seconds` or `--listen-seconds` to adjust the timing, or Ctrl+C to exit early.

## Read the result

- `Cube advertisement` confirms Windows can see the configured Bluetooth address. The main service can be absent from advertisements and still appear during GATT discovery. [Rescue toolkit troubleshooting](https://github.com/aricneto/moyu_v10_rescue#troubleshooting)
- If `BleakDeviceNotFoundError` follows `Cube advertisement`, Windows saw the scan packet and failed to open the BLE device. Wake the cube again and make sure any phone app has disconnected before retrying. [Microsoft BluetoothLEDevice documentation](https://learn.microsoft.com/en-us/uwp/api/windows.devices.bluetooth.bluetoothledevice.frombluetoothaddressasync)
- `Subscribed` confirms the Windows BLE stack enabled notifications on the expected GATT characteristic. Zero packets are consistent with the V10 AI needing an application initialization request. Live move telemetry and facelet reporting still need hardware verification. [V10 AI protocol notes](https://github.com/lukeburong/weilong-v10-ai-protocol#cube-info-0xa1)
- The run prints its log path under `moyu_v10_diagnostics/logs`. Each JSONL event includes UTC and monotonic host timestamps. A notification event also includes the characteristic UUID, byte length, and raw hex. Its timestamp records host receipt.

The default test limits BLE operations to scanning, connecting, listing GATT metadata, subscribing on the main service, and disconnecting. The subscription sets the standard BLE client configuration descriptor for the active connection, which can temporarily occupy the cube's BLE link until the script disconnects. [Bleak client documentation](https://bleak.readthedocs.io/en/latest/api/client.html)

## Verify the protocol or request Cube Info

Run the encryption checks offline with `--verify-protocol`. The checks use three captured V10 AI packets and a separate .NET AES-CBC calculation for this cube's outgoing request. [Captured-packet fixtures](https://github.com/aricneto/moyu_v10_rescue/blob/master/tests/test_crypto_vectors.py)

```powershell
uv --directory .\moyu_v10_diagnostics run main.py --verify-protocol
```

With explicit approval for a live test, add `--cube-info` to send one encrypted `0xA1` request. The script repeats the offline checks, verifies the cube's address and advertisement, and subscribes before sending. It records the raw request, raw notifications, and decoded hardware and firmware versions when the expected response arrives. A timeout ends the run without retrying the write. [Cube Info protocol](https://github.com/lukeburong/weilong-v10-ai-protocol#cube-info-0xa1)

## Listen for moves

Wake the cube, run the command below, then make slow single face turns once `Ready` appears. Use `--listen-seconds` to set the listening window or Ctrl+C to stop early.

```powershell
uv --directory .\moyu_v10_diagnostics run main.py --moves --listen-seconds 60
```

This mode uses the same one-request initialization and keeps listening after the Cube Info reply. It shows decoded turns and their packet counter. The JSONL log keeps all raw notifications, decrypted packets, five-slot move histories, and cube-reported intervals. Only the newest slot of the first packet is shown as a live turn, since earlier slots may predate the connection. For later packets, the counter delta identifies new turns and can recover up to five turns from one packet. Other opcodes are logged when they arrive. [Move packet layout](https://github.com/lukeburong/weilong-v10-ai-protocol#cube-move-0xa5), [csTimer move tracking](https://github.com/cs0x7f/cstimer/blob/master/src/js/hardware/moyu32cube.js#L249-L296)

## Reference review

- GitHub's history shows a July 2025 update to the protocol's advertisement notes, a November 2026 revert to the earlier rescue workflow, and August and November 2026 changes to csTimer's MoYu driver. [Protocol history](https://github.com/lukeburong/weilong-v10-ai-protocol/commits/main/), [rescue history](https://github.com/aricneto/moyu_v10_rescue/commits/master/), [csTimer driver history](https://github.com/cs0x7f/cstimer/commits/master/src/js/hardware/moyu32cube.js)
- The protocol write-up and the two implementations agree on the main service and characteristic UUIDs. The AES-CBC description in the handover omits the overlapping-block processing used for 20-byte packets. The references describe or implement the normal requests with zero-filled payloads and no separate checksum field. csTimer subscribes first, then requests cube info, state, and battery in that order. [Protocol write-up](https://github.com/lukeburong/weilong-v10-ai-protocol), [rescue crypto source](https://github.com/aricneto/moyu_v10_rescue/blob/master/moyu_v10_rescue/crypto.py), [csTimer driver](https://github.com/cs0x7f/cstimer/blob/master/src/js/hardware/moyu32cube.js)
- The csTimer driver has a fallback MAC guess based on the name. For `WCU_MY32_7170` it would guess `CF:30:16:00:71:70`, which differs from the address recorded in nRF Connect. An incorrect MAC was also the reported cause of a silent connection in csTimer issue #518. The current driver includes a workaround for the historical Chromium manufacturer-data issue that affected unbound cubes. [csTimer driver](https://github.com/cs0x7f/cstimer/blob/master/src/js/hardware/moyu32cube.js#L93-L155), [csTimer issue #518](https://github.com/cs0x7f/cstimer/issues/518)
- The rescue toolkit documents a V10 AI with a corrupted identity record and tries multiple key derivations during its active protocol test. Its captured packets validate the codec using another V10 AI. The protocol repository also has an open issue about the gyroscope coordinate convention. [Rescue toolkit](https://github.com/aricneto/moyu_v10_rescue), [rescue protocol source](https://github.com/aricneto/moyu_v10_rescue/blob/master/moyu_v10_rescue/cube_protocol.py), [quaternion issue](https://github.com/lukeburong/weilong-v10-ai-protocol/issues/5)
