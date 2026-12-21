from concurrent.futures import ThreadPoolExecutor
from collections import defaultdict
import pathlib, re, subprocess, urllib.parse
urls=defaultdict(set)
for source in pathlib.Path('site').glob('*.md'):
    for address in re.findall(r'\]\((https://[^)\s]+)\)', source.read_text()):
        path,fragment=urllib.parse.urldefrag(address)
        urls[path].add(fragment)
def verify(url):
    p=subprocess.run(['curl','-LsS','--proto','=https','--proto-redir','=https','--compressed','--retry','1','--connect-timeout','6','--max-time','14','-w','\n%{http_code}',url],capture_output=True)
    data,_,status=p.stdout.rpartition(b'\n')
    if status != b'200':
        print('HTTP', status, url, flush=True)
    else:
        body=data.decode(errors='replace')
        for fragment in sorted(urls[url]):
            if fragment and not re.search(r'(?:id|name)=["\']?'+re.escape(fragment)+r'["\' >]',body) and not re.fullmatch('L[0-9]+-L[0-9]+',fragment):
                print('ANCHOR',url+'#'+fragment,flush=True)
print('Checking',len(urls),'documents with',sum(len(v) for v in urls.values()),'unique links.',flush=True)
with ThreadPoolExecutor(max_workers=7) as pool:
    list(pool.map(verify,urls))
