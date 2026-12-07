@echo off
rem browsitory FOLDER... (#1339): the app itself is tauri-app.exe, in this folder.
rem start returns at once instead of waiting for the app to close.
start "" "%~dp0tauri-app.exe" %*
