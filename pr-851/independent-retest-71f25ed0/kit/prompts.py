# Print the text blocks of every session/prompt (and session method names) Nori wrote to an agent.
import json,sys
for l in open(sys.argv[1]):
    try: m=json.loads(l)
    except: continue
    meth=m.get('method')
    if meth and meth!='session/prompt': print('>>',meth, json.dumps(m.get('params',{}))[:160])
    if meth=='session/prompt':
        print('=====PROMPT=====')
        for b in m['params']['prompt']:
            t=b.get('text','')
            if t.startswith('<context>'): t='<context …>'
            print('--block--'); print(t)
