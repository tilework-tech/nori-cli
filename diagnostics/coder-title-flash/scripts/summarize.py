import json, base64, glob, os, re, subprocess, sys
ESC = b'\x1b'
rows = []
for f in sorted(glob.glob(sys.argv[1] + '/*.jsonl')):
    b = b''.join(base64.b64decode(json.loads(l)['b64']) for l in open(f))
    d = json.loads(subprocess.check_output(['node', os.path.join(os.path.dirname(os.path.abspath(__file__)), 'replay.mjs'), f]))
    rows.append(dict(run=f.split('/')[-1][:-6], osc7501=b.count(ESC + b']7501;'), osc0=b.count(ESC + b']0;'),
        osc2=b.count(ESC + b']2;'), bel_cut_titles=len(re.findall(ESC + rb'\][02];\x07 ', b)),
        xterm_title_changes=d['titleChanges'], intact_spinner_titles=d['spinnerTitles'],
        grid_rows_with_title_text=d['hitRows'], composer_flashes=d['flashes'], flash_ms=d['flashMs'],
        final_composer=(d['lastComposer'] or {}).get('line', '')))
json.dump(rows, open(sys.argv[2], 'w'), indent=1, ensure_ascii=False)
print(f"{'run':34} 7501  osc0 osc2 BELcut spinOK rows  composer-flashes")
for r in rows:
    print(f"{r['run']:34} {r['osc7501']:4} {r['osc0']:5} {r['osc2']:4} {r['bel_cut_titles']:6} {r['intact_spinner_titles']:6} {str(r['grid_rows_with_title_text']):5} {r['composer_flashes']} {r['flash_ms']}")
