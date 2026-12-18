from pathlib import Path
import hashlib, json, zipfile
base=Path(__file__).parent
m=json.loads((base/'plugin.json').read_text(encoding='utf-8'))
dest=base/(m['id']+'-'+m['version']+'.nekoplugin')
with zipfile.ZipFile(dest,'w',zipfile.ZIP_DEFLATED,compresslevel=9) as z:
    for f in [base/'plugin.json',base/'LICENSE',base/'target/release'/m['entry']['program']]:
        info=zipfile.ZipInfo(f.name,(2026,1,1,0,0,0))
        info.compress_type=zipfile.ZIP_DEFLATED
        z.writestr(info,f.read_bytes())
print(dest.name, dest.stat().st_size, hashlib.sha256(dest.read_bytes()).hexdigest())
