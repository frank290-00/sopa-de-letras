@echo off
rem Compila el proyecto, abre el servidor en otra ventana y luego el cliente.
rem Uso:  ejecutar.bat [puerto]      (por defecto 5000)
chcp 65001 >nul
cd /d "%~dp0"

set PUERTO=%1
if "%PUERTO%"=="" set PUERTO=5000

echo == Compilando (la primera vez tarda unos minutos) ==
cargo build --release
if errorlevel 1 (
    echo.
    echo No se pudo compilar. Revisa que Rust este instalado: https://rustup.rs
    pause
    exit /b 1
)

echo == Abriendo el servidor en el puerto %PUERTO% ==
start "Servidor Sopa de letras" cmd /k "chcp 65001 >nul & target\release\servidor.exe %PUERTO%"

timeout /t 1 >nul
echo == Abriendo el cliente ==
start "" target\release\cliente.exe
