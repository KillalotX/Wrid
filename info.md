# MoYu WeiLong WRM V10 AI – Python BLE Diagnostic Tool

## 1. Project objective

Create a small standalone Python application for Windows to communicate directly with a MoYu WeiLong WRM V10 AI smart Rubik's cube over Bluetooth Low Energy (BLE).

The initial objective is to verify the cube's functionality independently of the official MoYu application.

This is also a preliminary investigation for a larger future Rust-based cube timer and analysis application. Keep this Python project independent of that project.

Prioritise simplicity, safe communication, comprehensive logging and incremental verification over GUI development.

## 2. Background

The cube is brand new and was received on 2026-12-15.

The official WCE Cube Android application fails during account registration:

- Email verification code is received successfully.
- Submitting the registration form results in "Network Exception".
- Both Wi-Fi and mobile data have been tested.
- The cube wakes up when turning its faces.
- The LED on the white face blinks.
- Both Android and Windows can discover the cube.
- Android nRF Connect successfully connects, bonds and discovers GATT services.

The registration issue appears independent of basic BLE connectivity.

## 3. Confirmed hardware information

The following information was obtained directly from nRF Connect on Android.

```text
Model: MoYu WeiLong WRM V10 AI
Device name: WCU_MY32_7170
MAC address: CF:30:16:01:71:70
BLE connection: Successful
Bonding: Successful
GATT discovery: Successful
```

### Main communication service

Service UUID:

```text
0783b03e-7735-b5a0-1760-a305d2795cb0
```

Write characteristic:

```text
0783b03e-7735-b5a0-1760-a305d2795cb2
```

Properties:

- Write
- Write Without Response

Notification characteristic:

```text
0783b03e-7735-b5a0-1760-a305d2795cb1
```

Properties:

- Notify

Descriptors include 0x2901 and 0x2902.

### Secondary service (reported OTA firmware interface)

Service UUID:

```text
02f00000-0000-0000-0000-00000000fe00
```

| Characteristic UUID suffix | Properties |
|---|---|
| ff00 | Read |
| ff01 | Write, Write Without Response |
| ff02 | Notify, Read |
| ff03 | Read |

The ff02 characteristic displayed the ASCII value `ntf_enable` during testing.

Do not interact with this secondary service during initial development.

## 4. Tests already performed

- [x] Wake cube by turning faces.
- [x] Discover cube on Android.
- [x] Discover cube on Windows.
- [x] Establish BLE connection using nRF Connect.
- [x] Discover GATT services.
- [x] Discover GATT characteristics.
- [x] Subscribe to the main notification characteristic.
- [x] Attempt to receive notifications while turning cube faces.
- [ ] Send encrypted initialization command.
- [ ] Receive cube information.
- [ ] Receive battery information.
- [ ] Receive cube state.
- [ ] Receive move telemetry.
- [ ] Receive gyroscope telemetry.

No notifications were received when turning the cube after subscribing to the main notification characteristic.

The likely explanation is that the cube requires an application-level initialization command.

No application-level commands have intentionally been written to the cube during testing.

## 5. Existing protocol references

Investigate these repositories before implementing communication:

### Reverse-engineered protocol documentation

https://github.com/lukeburong/weilong-v10-ai-protocol

### Existing Python diagnostic and rescue toolkit

https://github.com/aricneto/moyu_v10_rescue

### csTimer source code

https://github.com/cs0x7f/cstimer

Inspect the actual source code and protocol documentation rather than relying solely on this handover.

Check repository availability, recent changes, known issues and compatibility with the V10 AI.

## 6. Preliminary protocol information

The protocol reportedly uses AES-128-CBC encryption with a key and IV derived partly from the cube's MAC address.

The following message identifiers have been identified in previous research:

| Opcode | Reported purpose |
|---|---|
| 0xA1 | Initialization and hardware/firmware information |
| 0xA3 | Complete cube facelet state |
| 0xA4 | Battery information |
| 0xA5 | Move history and timing |
| 0xAB | Gyroscope orientation |
| 0xAC | Gyroscope configuration |

Move notifications reportedly contain:

- A move counter.
- The last five moves.
- Timing information for those moves.

Gyroscope data reportedly includes quaternion orientation.

These protocol details have not yet been verified against the physical cube.

Verify the exact packet format, encryption, key derivation, IV derivation, padding, checksums if applicable, byte order and initialization sequence before implementing command transmission.

## 7. Important hardware safety precaution

There are reports of persistent device identity or configuration corruption caused by incorrectly constructed or encrypted commands on the V10 AI.

Treat this as a potential firmware vulnerability until investigated.

The initial diagnostic application must:

- Never transmit arbitrary or malformed commands.
- Never send unencrypted protocol commands.
- Never attempt brute-force protocol discovery.
- Never perform firmware updates.
- Never write to the OTA service.
- Never modify persistent cube configuration.
- Never automatically reset the cube.
- Never use rescue or recovery commands during normal operation.
- Verify encryption against independently established test vectors before transmitting.
- Stop if the device identity or protocol compatibility is uncertain.

If reliable encryption test vectors or a verified initialization implementation cannot be established, stop at passive BLE diagnostics and report the blocker.

## 8. Proposed technology stack

- Python 3.12
- Bleak for cross-platform BLE communication
- PyCryptodome for AES encryption/decryption
- asyncio
- Standard Python logging
- pytest for protocol unit tests
- JSONL for raw communication logs

Target Windows initially.

Suggested dependency installation:

```powershell
pip install bleak pycryptodome pytest
```

## 9. Proposed project structure

```text
moyu_v10_diagnostics/
├── main.py
├── config.py
├── ble_client.py
├── protocol.py
├── decoder.py
├── requirements.txt
├── README.md
├── tests/
│   ├── test_encryption.py
│   └── test_decoder.py
└── logs/
```

This structure is provisional. Avoid unnecessary abstraction for a small diagnostic application.

## 10. Development milestones

### Milestone 1 – Passive BLE diagnostics

- Scan for nearby BLE devices.
- Identify the configured cube.
- Print device name, address and available advertising data.
- Connect to the cube.
- Discover and print services and characteristics.
- Subscribe to the main notification characteristic.
- Log incoming raw notifications.
- Disconnect cleanly.

No application-level command transmission.

### Milestone 2 – Protocol verification

- Study existing implementations.
- Implement MAC-based key and IV derivation.
- Implement encryption and decryption.
- Verify against independently established test vectors.
- Implement packet construction and validation.
- Test malformed packet handling locally without transmitting malformed packets.

### Milestone 3 – Initialization

- Construct the verified initialization command.
- Log the plaintext and encrypted outgoing packet.
- Transmit the initialization command only after verification and explicit approval.
- Receive and decrypt the response.
- Identify hardware and firmware information.

### Milestone 4 – Basic cube information

- Retrieve battery percentage.
- Retrieve complete cube state.
- Verify reported state against a physically solved cube.

### Milestone 5 – Move telemetry

- Perform individual known face turns.
- Verify face and direction decoding.
- Verify double turns.
- Investigate move counters and rollover.
- Investigate timestamp resolution and units.
- Investigate recovery using the reported move history.
- Reconstruct the cube state from individual moves.
- Compare reconstructed state against reported absolute state.

### Milestone 6 – Gyroscope

- Investigate quaternion format.
- Determine coordinate system and orientation conventions.
- Verify orientation against controlled physical rotations.
- Investigate sampling frequency and timestamps.
- Only enable gyro streaming if the necessary command is verified and its side effects are understood.

## 11. Logging requirements

Preserve raw data even when it cannot currently be decoded.

For every received or transmitted packet, consider recording:

- UTC timestamp.
- Host monotonic timestamp using `time.perf_counter_ns()`.
- Packet direction (RX/TX).
- Characteristic UUID.
- Raw encrypted bytes.
- Decrypted bytes, if available.
- Decoded opcode.
- Packet length.
- Move counter, if available.
- Decoded moves.
- Cube-reported timing information.
- Decoder errors.
- Connection events.

Use JSONL for machine-readable logging and normal console logging for interactive diagnostics.

Do not assume BLE notification arrival time is equivalent to the actual physical move time.

## 12. Long-term purpose

The knowledge gained from this project will eventually be used in a separate Rust-based smart cube timer application.

Future functionality includes:

- Automatic solve timing.
- Guided scramble verification.
- Complete solve reconstruction.
- Timestamped move history.
- CFOP stage detection.
- Cross and individual F2L pair timing.
- OLL and PLL case detection.
- Recognition and execution time analysis.
- Gyroscope-based rotation analysis.
- Historical performance analysis.

None of this advanced functionality is required in the Python diagnostic tool.

The Python project should primarily establish a reliable understanding of the hardware and communication protocol.

## 13. Instructions for the coding assistant

Start with Milestone 1 only.

Review the referenced protocol repositories and identify any inconsistencies with this handover.

Present a short implementation plan before generating code.

Keep the implementation simple and incremental.

Do not automatically proceed to encrypted command transmission. Complete passive BLE diagnostics and protocol verification first.

Report assumptions, uncertainties, risks and any potential hardware side effects explicitly.

Do not consider the cube fully functional until actual move telemetry and cube state reporting have been verified.