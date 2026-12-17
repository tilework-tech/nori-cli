import sys,difflib
def ans(p):
    L=[l.rstrip() for l in open(p)]
    i=max(i for i,l in enumerate(L) if 'notes please' in l)
    j=max(j for j,l in enumerate(L) if l.strip()=='Done.' or l.strip()=='• Done.')
    return [l for l in L[i+1:j+1] if l.strip()]
a=ans(sys.argv[1]); b=ans(sys.argv[2])
d=[l for l in difflib.unified_diff(b,a,lineterm='',n=0) if l[:1] in '+-' and not l.startswith(('+++','---'))]
print(len([l for l in d if l.startswith('+')]), len([l for l in d if l.startswith('-')]))
