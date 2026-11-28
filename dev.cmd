@echo off
rem Start the VeNet debug environment. Arguments go to scripts\dev.ps1, e.g. dev.cmd -Mode web
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\dev.ps1" %*
