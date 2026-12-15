import argparse
import json
from .adb import Adb

def main():
    parser = argparse.ArgumentParser(description="Redmi Monitor Studio diagnostics")
    parser.add_argument("address", help="IPv4 address[:port] of your display")
    parser.add_argument("--adb", default="adb", help="ADB executable")
    args = parser.parse_args()
    device = Adb(args.address, args.adb)
    device.connect()
    print(json.dumps(device.diagnose(), ensure_ascii=False, indent=2))

if __name__ == "__main__":
    main()
