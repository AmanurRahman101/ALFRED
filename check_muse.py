import json, urllib.request
url="https://openrouter.ai/api/v1/models"
with urllib.request.urlopen(url, timeout=30) as r:
    data=json.load(r)
ms=[m for m in data['data'] if 'muse' in m['id'].lower() or 'spark' in m['id'].lower()]
print(f"found {len(ms)}")
for m in ms[:20]:
    p=m.get('pricing',{})
    print(m['id'], "| prompt=",p.get('prompt'),"completion=",p.get('completion'),"ctx=",m.get('context_length'))
