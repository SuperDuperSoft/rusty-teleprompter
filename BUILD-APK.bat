@echo off
cd /d "%~dp0"
set LOGDIR=..\.tools\rustyprompter
set LOG=%LOGDIR%\build.log
if not exist "%LOGDIR%" mkdir "%LOGDIR%"
set PY=py -3
where py >nul 2>&1 || set PY=python
echo Building RustyPrompter. Several minutes.
%PY% scripts\build.py > "%LOG%" 2>&1
set RC=%ERRORLEVEL%
echo EXIT %RC% >> "%LOG%"
if %RC% neq 0 (echo BUILD FAILED. Log: %LOG%) else (echo Built: dist\RustyPrompter-Android.apk and dist\RustyPrompter-Windows.zip)
pause
exit /b %RC%
