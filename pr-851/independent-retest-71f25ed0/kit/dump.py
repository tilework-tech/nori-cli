# Summarize a transcript: meta lineage plus one line per entry (type, update kind, text excerpt).
import json,sys
for l in open(sys.argv[1]):
    m=json.loads(l); t=m.get('type')
    if t=='session_meta':
        print('META forked_from=',m.get('forked_from'),'acp=',m.get('acp_session_id'),'fork.src=',(m.get('fork') or {}).get('source_agent'),'carried=',(m.get('fork') or {}).get('turns_carried')); continue
    if t=='user': print('USER', repr(m.get('content'))[:70]); continue
    ev=m.get('event',{}).get('event',{}); u=ev.get('update',{}) or {}
    c=u.get('content'); txt=c.get('text','') if isinstance(c,dict) else ''
    req=ev.get('request'); title=req.get('toolCall',{}).get('title','') if isinstance(req,dict) else ''
    kind=u.get('sessionUpdate') or ev.get('message_type') or ev.get('type') or '?'
    if kind in ('session_info_update',): continue
    print(' ',kind, repr(txt)[:60] if txt else '', title)
