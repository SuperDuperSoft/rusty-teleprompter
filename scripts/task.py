"""Run a build tool with isolated Cargo/Rust/linker paths."""
from pathlib import Path
import os
import subprocess
import sys
import shutil
ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT.parent / '.tools/rustyprompter'
env = os.environ.copy()
env['CARGO_HOME'] = str(TOOLS / 'cargo')
env['RUSTUP_HOME'] = str(TOOLS / 'rustup')
env['PATH'] = os.pathsep.join([str(TOOLS / 'cargo/bin'), str(TOOLS / 'w64devkit/bin'), str(TOOLS / 'dx'), env.get('PATH', '')])
env['CARGO_BUILD_JOBS'] = '2'
env['CARGO_TERM_COLOR'] = 'never'
env['CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER'] = str(TOOLS / 'w64devkit/bin/gcc.exe')
env['CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS'] = '-C link-self-contained=yes'
_toolchains = TOOLS / 'rustup/toolchains'
_found = sorted(_toolchains.rglob('libgcc_eh.a'), key=lambda p: (not p.relative_to(_toolchains).parts[0].startswith('stable-'), str(p)))
if not _found:
    sys.exit('Rust toolchain not found in ' + str(TOOLS) + '. Run: python scripts\\bootstrap.py')
runtime = _found[0].parent
env['LIBRARY_PATH'] = str(runtime)
if __name__ == '__main__':
    command = sys.argv[1:]
    if not command:
        sys.exit('usage: python scripts\\task.py <command> [args]')
    command[0] = shutil.which(command[0], path=env['PATH']) or command[0]
    sys.exit(subprocess.call(command, cwd=ROOT, env=env))
