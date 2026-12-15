# Redmi Monitor Studio

面向 Redmi G Pro 27U 系列智能显示器的桌面管理与功能增强工具。

将显示器的画质、游戏、音频和系统设置集中到电脑端，支持通过无线 ADB 与蓝牙管理设备，让智能显示器更好地融入桌面工作环境。

## 功能规划

| 模块 | 功能 |
| --- | --- |
| 设备管理 | ADB / BLE 连接、设备识别、自动重连 |
| 显示控制 | 信号源、亮度、色温、色域、HDR、MiniLED 控光 |
| 游戏功能 | VRR、双模刷新率、游戏辅助设置 |
| 音频管理 | 音量、静音、键盘音量键、内置麦克风接入 |
| 系统增强 | 4K UI、设备诊断、配置备份与恢复 |
| 桌面集成 | 系统托盘、全局快捷键、自动化预设 |

## 目标设备

| 型号 | EDID | 开发优先级 |
| --- | --- | --- |
| Redmi G Pro 27U 2025 | `XMI27B3` | 优先适配 |
| Redmi G Pro 27U 2026 | `XMI3009` | 后续适配 |

## 开发路线

1. 统一设备通信与控制核心，整合现有 ADB、BLE 方案。
2. 完成 2025 款基础功能与画质控制适配。
3. 探索原生 4K UI 与内置麦克风接入。
4. 完善桌面客户端、自动化预设及跨型号支持。

当前版本：`v0.1.0-dev` · 项目初始化阶段。

## 致谢

- [Mimonitor Toolbox](https://github.com/YiHoooong/Mimonitor_Toolbox) — 显示参数控制与设备通信研究。
- [MonitorSwitch](https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch) — 2025 款设备控制与 BLE 研究。
