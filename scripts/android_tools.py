"""Prepare free Android build tools in the parent workspace's .tools directory."""
from pathlib import Path
import hashlib,os,shutil,subprocess,zipfile
ROOT=Path(__file__).resolve().parents[1]
TOOLS=ROOT.parent/'.tools'
DOWNLOADS=TOOLS/'rustyprompter'
DOWNLOADS.mkdir(parents=True,exist_ok=True)
def download(url,name,sha256=None):
    path=DOWNLOADS/name
    if not path.exists():
        # Download to a .part file first, so an interrupted download is never mistaken for the archive.
        partial=path.with_suffix(path.suffix+'.part')
        subprocess.run(['curl.exe','-fLsS','--retry','2','--max-time','300',url,'-o',str(partial)],check=True)
        if sha256 and hashlib.sha256(partial.read_bytes()).hexdigest()!=sha256:
            partial.unlink();raise RuntimeError(name+' failed its checksum; run again')
        partial.replace(path)
    return path
if not (TOOLS/'jdk/bin/java.exe').exists():
    with zipfile.ZipFile(download('https://aka.ms/download-jdk/microsoft-jdk-17.0.20.1-windows-x64.zip','jdk17.zip','3d9006956fc8af5601cd24ffc4f468bef48279c7ebd8171b9bdf90d0aabfbf1f'))as z:
        base=z.namelist()[0].split('/')[0];z.extractall(DOWNLOADS/'jdk-extract')
    shutil.move(str(DOWNLOADS/'jdk-extract'/base),TOOLS/'jdk')
if not (TOOLS/'gradle-8.11.1/bin/gradle.bat').exists():
    with zipfile.ZipFile(download('https://services.gradle.org/distributions/gradle-8.11.1-bin.zip','gradle.zip','f397b287023acdba1e9f6fc5ea72d22dd63669d59ed4a289a29b1a76eee151c6'))as z:z.extractall(TOOLS)
sdk=TOOLS/'android-sdk'
if not (sdk/'cmdline-tools/latest/bin/sdkmanager.bat').exists():
    with zipfile.ZipFile(download('https://dl.google.com/android/repository/commandlinetools-win-13114758_latest.zip','android-cli.zip','98b565cb657b012dae6794cefc0f66ae1efb4690c699b78a614b4a6a3505b003'))as z:z.extractall(DOWNLOADS/'sdk-extract')
    (sdk/'cmdline-tools').mkdir(parents=True,exist_ok=True)
    shutil.move(str(DOWNLOADS/'sdk-extract/cmdline-tools'),sdk/'cmdline-tools/latest')
env=os.environ.copy();env['JAVA_HOME']=str(TOOLS/'jdk');env['PATH']=str(TOOLS/'jdk/bin')+os.pathsep+env.get('PATH','')
manager=sdk/'cmdline-tools/latest/bin/sdkmanager.bat'
subprocess.run([str(manager),'--sdk_root='+str(sdk),'--licenses'],input='y\n'*30,text=True,env=env,check=True)
subprocess.run([str(manager),'--sdk_root='+str(sdk),'platforms;android-35','build-tools;35.0.0','platform-tools'],env=env,check=True)
print('Android toolchain ready.')
