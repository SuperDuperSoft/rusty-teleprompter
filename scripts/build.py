"""Build RustyPrompter's Rust companion and offline Android host."""
from pathlib import Path
import argparse
import hashlib
import json
import os
import secrets
import shutil
import subprocess
import sys
import zipfile
from task import ROOT, TOOLS, env

parser=argparse.ArgumentParser()
parser.add_argument('--skip-ui',action='store_true')
parser.add_argument('--android-only',action='store_true')
parser.add_argument('--windows-only',action='store_true')
parser.add_argument('--skip-tests',action='store_true')
args=parser.parse_args()
DIST=ROOT/'dist';DIST.mkdir(exist_ok=True)

def run(command,cwd=ROOT):
    command=[str(x) for x in command]
    command[0]=shutil.which(command[0],path=env['PATH']) or command[0]
    subprocess.run(command,cwd=cwd,env=env,check=True)

def zip_folder(source,target):
    with zipfile.ZipFile(target,'w',zipfile.ZIP_DEFLATED,strict_timestamps=False)as archive:
        for path in source.rglob('*'):
            if path.is_file():archive.write(path,source.name+'/'+path.relative_to(source).as_posix())

def download(url,archive,sha256=None):
    """Download to a .part file first, so an interrupted download is never mistaken for the archive."""
    partial=archive.with_suffix(archive.suffix+'.part')
    run(['curl.exe','-fLsS','--retry','2',url,'-o',partial])
    if sha256 and hashlib.sha256(partial.read_bytes()).hexdigest()!=sha256:
        partial.unlink();raise RuntimeError(archive.name+' failed its checksum; run again')
    partial.replace(archive)

def model_folder():
    """The small English Vosk model, shared by the PC and Android builds."""
    for folder in [ROOT/'android/app/src/main/assets/model-en-us',ROOT.parent/'android/app/src/main/assets/model-en-us',TOOLS/'model/vosk-model-small-en-us-0.15']:
        if (folder/'am/final.mdl').exists():return folder
    archive=TOOLS/'vosk-model.zip'
    download('https://alphacephei.com/vosk/models/vosk-model-small-en-us-0.15.zip',archive,'30f26242c4eb449f948e42cb302dd7a686cb29a3423a8367f99ff41780942498')
    with zipfile.ZipFile(archive) as z:z.extractall(TOOLS/'model')
    return TOOLS/'model/vosk-model-small-en-us-0.15'

def prepare_voice(target):
    """libvosk.dll with its MinGW runtime DLLs, and the model, for reading on the PC."""
    names=['libvosk.dll','libgcc_s_seh-1.dll','libstdc++-6.dll','libwinpthread-1.dll']
    source=TOOLS/'vosk-win64'
    if not all((source/n).exists() for n in names):
        archive=TOOLS/'vosk-win64.zip'
        download('https://github.com/alphacep/vosk-api/releases/download/v0.3.45/vosk-win64-0.3.45.zip',archive)
        with zipfile.ZipFile(archive) as z:
            for member in z.namelist():
                if member.rsplit('/',1)[-1] in names:
                    source.mkdir(parents=True,exist_ok=True)
                    (source/member.rsplit('/',1)[-1]).write_bytes(z.read(member))
    VOSK_SHA256={'libvosk.dll':'9331c2f6a32cf77141af27c9750e79532718f51bbc2e3cea3c60f14ca4251e4e','libgcc_s_seh-1.dll':'201bf8a54ebb490f93ea4beb20740a483bf67036b90b5720f32d0c746a72d1e9','libstdc++-6.dll':'a1d96a848a567d7657e152cfe92e2fd62da412968cc11ec8bdb04bf20ebc5747','libwinpthread-1.dll':'92caeb8a4ea281c674003462a233f3b445b685b0a6f93eb11254feda2dda9cde'}
    for n in names:
        if hashlib.sha256((source/n).read_bytes()).hexdigest()!=VOSK_SHA256[n]:raise RuntimeError(n+' does not match the pinned Vosk 0.3.45 build; delete '+str(source)+' and rebuild')
    target.mkdir(parents=True,exist_ok=True)
    for n in names:shutil.copy2(source/n,target/n)
    shutil.copytree(model_folder(),target/'model-en-us',dirs_exist_ok=True)

if not args.skip_tests:run(['cargo','test','--locked','-p','rusty-core','-p','rusty-companion'])
if not args.skip_ui:
    from bundle_ui import bundle
    bundle()
web=ROOT/'web-dist'
if not (web/'index.html').exists():raise RuntimeError('Build the Dioxus UI first; web-dist/index.html is missing.')
if not args.android_only:
    run(['cargo','build','--locked','-p','rusty-companion','--release'])
    windows=DIST/'RustyPrompter'
    if windows.exists():
        # Start empty, so files an earlier build left behind are not shipped.
        resolved=windows.resolve()
        assert resolved.is_relative_to(DIST.resolve()) and resolved.name=='RustyPrompter'
        shutil.rmtree(resolved)
    windows.mkdir()
    shutil.copy2(ROOT/'target/release/rusty-companion.exe',windows/'RustyPrompter.exe')
    shutil.copytree(web,windows/'web',dirs_exist_ok=True)
    for name in ['INSTALL.md','README.md','THIRD_PARTY_NOTICES.md','VALIDATION.md','LICENSE','NOTICE']:
        if (ROOT/name).exists():shutil.copy2(ROOT/name,windows/name)
    if (ROOT/'licenses').exists():shutil.copytree(ROOT/'licenses',windows/'licenses',dirs_exist_ok=True)
    prepare_voice(windows/'voice')
    zip_folder(windows,DIST/'RustyPrompter-Windows.zip')

if not args.windows_only:
    shared=ROOT.parent/'.tools'
    for path in ['jdk/bin/java.exe','android-sdk/build-tools/35.0.0','gradle-8.11.1/bin/gradle.bat']:
        if not (shared/path).exists():raise RuntimeError('Prepare Android SDK/JDK/Gradle first. See INSTALL.md development instructions.')
    env['JAVA_HOME']=str(shared/'jdk');env['ANDROID_HOME']=str(shared/'android-sdk');env['GRADLE_USER_HOME']=str(shared/'gradle-cache')
    env['PATH']=str(shared/'jdk/bin')+os.pathsep+env['PATH']
    (ROOT/'android/local.properties').write_text('sdk.dir='+str(shared/'android-sdk').replace('\\','/')+'\n')
    assets=ROOT/'android/app/src/main/assets';assets.mkdir(parents=True,exist_ok=True)
    destination=assets/'web'
    if destination.exists():
        resolved=destination.resolve()
        assert resolved.is_relative_to(ROOT.resolve()) and resolved.name=='web'
        shutil.rmtree(resolved)
    shutil.copytree(web,destination)
    model=assets/'model-en-us'
    if not (model/'am/final.mdl').exists():shutil.copytree(model_folder(),model,dirs_exist_ok=True)
    notices=assets/'notices';notices.mkdir(exist_ok=True)
    for name in ['THIRD_PARTY_NOTICES.md','LICENSE','NOTICE']:
        if (ROOT/name).exists():shutil.copy2(ROOT/name,notices/name)
    if (ROOT/'licenses').exists():shutil.copytree(ROOT/'licenses',notices/'licenses',dirs_exist_ok=True)
    signing=ROOT/'.signing';signing.mkdir(exist_ok=True);config=signing/'config.json'
    if not config.exists():config.write_text(json.dumps({'password':secrets.token_urlsafe(32)},indent=2))
    env['RUSTYPROMPTER_STORE_PASSWORD']=json.loads(config.read_text())['password']
    if not (signing/'rustyprompter.jks').exists():run([shared/'jdk/bin/keytool.exe','-genkeypair','-keystore',signing/'rustyprompter.jks','-storepass:env','RUSTYPROMPTER_STORE_PASSWORD','-keypass:env','RUSTYPROMPTER_STORE_PASSWORD','-alias','rustyprompter','-keyalg','RSA','-keysize','3072','-validity','10000','-dname','CN=RustyPrompter local application'])
    run([shared/'gradle-8.11.1/bin/gradle.bat','--no-daemon','--console=plain','lintRelease','assembleRelease'],ROOT/'android')
    shutil.copy2(ROOT/'android/app/build/outputs/apk/release/app-release.apk',DIST/'RustyPrompter-Android.apk')
    # The private signing backup is kept out of dist, so sharing the release folder never shares the key.
    backups=ROOT/'.signing-backup';backups.mkdir(exist_ok=True)
    legacy=DIST/'RustyPrompter-Signing-Backup.zip'
    if legacy.exists():
        # A backup written into dist by an older build is moved out, never deleted.
        kept=backups/'RustyPrompter-Signing-Backup-from-dist.zip'
        if kept.exists():raise RuntimeError('Move '+str(legacy)+' somewhere private; dist must not hold the signing backup.')
        shutil.move(str(legacy),str(kept))
    with zipfile.ZipFile(backups/'RustyPrompter-Signing-Backup.zip','w',zipfile.ZIP_DEFLATED)as z:
        for path in signing.iterdir():
            if path.is_file():z.write(path,path.name)
    print('Private signing backup (keep it private, never publish it): '+str(backups/'RustyPrompter-Signing-Backup.zip'),flush=True)
print('RustyPrompter packages built in '+str(DIST),flush=True)
