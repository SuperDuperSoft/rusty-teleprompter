"""Archive only this new app's source and verified delivery artifacts."""
from pathlib import Path
import hashlib,json,zipfile
from task import ROOT

dist=ROOT/'dist';dist.mkdir(exist_ok=True)
excluded={'.git','.superpowers','target','dist','.signing','.signing-backup','.gradle','build','web-dist','__pycache__','model-en-us','web','notices'}
with zipfile.ZipFile(dist/'RustyPrompter-Source.zip','w',zipfile.ZIP_DEFLATED,strict_timestamps=False)as archive:
    for path in ROOT.rglob('*'):
        rel=path.relative_to(ROOT)
        if path.is_file() and not(set(rel.parts)&excluded)and path.name!='local.properties':
            archive.write(path,'RustyPrompter-Source/'+rel.as_posix())
# Only what this build produced: a Windows-only or Android-only build has no file for the other.
# The private signing backup is not a delivery artifact and is never listed.
names=[name for name in ['RustyPrompter-Android.apk','RustyPrompter-Windows.zip','RustyPrompter-Source.zip'] if (dist/name).exists()]
(dist/'SHA256SUMS.txt').write_text('\n'.join(hashlib.sha256((dist/name).read_bytes()).hexdigest()+'  '+name for name in names)+'\n')
print('Source archive and delivery checksums ready.')
