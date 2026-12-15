# Redmi Monitor Studio

面向 Redmi G Pro 27U 智能显示器的统一管理与功能增强工具。

> 当前阶段：v0.1.0-dev，研究与开发中，尚未发布可用版本。

## 开发目标

- 优先适配 2025 款（XMI27B3），随后验证 2026 款（XMI3009）。
- 统一 ADB 与 BLE 通信、设备状态及参数管理，消除重复实现。
- 整合信号源、背光、音量、HDR/SDR、MiniLED、VRR 和游戏功能；以实机验证为准。
- 研究原生 4K UI、内置麦克风接管及可逆的系统增强。
- 默认不需要 Root；设备配置修改应具备验证和恢复路径。

## 上游研究参考

- [MonitorSwitch](https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch)：MIT 许可；2025 款基础控制与 BLE 的参考。
- [Mimonitor Toolbox](https://github.com/YiHoooong/Mimonitor_Toolbox)：画质、游戏功能与 ADB 架构参考；源码复用前须确认授权。

本仓库目前仅包含项目说明，尚未导入上游代码或完成设备测试。第三方代码复用须保留适用的许可与版权声明。
