# 上游功能整合

## 固定参考版本

- [MonitorSwitch @ 23750fa](https://github.com/HanHan666666/redmi-g-pro-27u-monitorswitch/tree/23750fa7e3f47f9096bd9a30dfae264ff63c5154)：MIT；BLE 协议的 Python 移植保留原许可证。
- [Mimonitor Toolbox @ 1aa4b25](https://github.com/YiHoooong/Mimonitor_Toolbox/tree/1aa4b25ea737a72ff6d4c94442021f0942293ab5)：功能及接口研究参考；该版本仓库根目录未确认许可证，暂不复制其源码或二进制。

## 去重矩阵

| 功能 | 首选研究来源 | 统一实现状态 |
|---|---|---|
| 型号与信号源映射 | 两者 | profiles.py；2025 排除 USB-C |
| BLE 消息编码、解码、分帧 | MonitorSwitch | ble_protocol.py；待接入 GATT |
| ADB 地址、连接、诊断 | 两者 | adb.py；标准接口独立实现 |
| 信号源控制、背光、音量 | MonitorSwitch | 待实机验证及统一执行层 |
| HDR/SDR、MiniLED、画质及游戏 | Toolbox | 待独立适配 |
| 4K UI | Toolbox | 待验证实际合成分辨率 |
| 麦克风 | 新功能 | 待验证标准音频采集 |
| 保活与重连 | 两者 | 待统一生命周期 |
| 托盘和全局快捷键 | 两者 | 待桌面客户端 |

## 核心原则

单一设备能力表、单一状态源、单一功能入口，通信方式作为适配器。BLE 协议与设备能力校验分离；不支持的输入不向设备下发。显示器硬件写入要回读实际状态，不把命令返回成功当作硬件生效。

## 开发验证

Python 3.10+。在仓库根目录运行：

    python -m unittest discover -s tests -v
    python -m redmi_monitor 192.168.2.100

诊断命令需要已开启无线 ADB 并完成设备授权。当前只读取信息；不自动部署服务。诊断报告保留在本地，不提交设备指纹或网络信息。
