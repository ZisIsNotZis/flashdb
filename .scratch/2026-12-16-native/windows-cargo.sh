#!/bin/bash
exec powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$(wslpath -w "$(dirname "$0")/windows-cargo.ps1")" "$@"
