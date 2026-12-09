"""生成器の出力に残った素の整数の `x.wrapping_add(y)` などを `core.num.Wrapping<T>` の式に書き換える (決定 29)。

`ksn fix` (E2093) が直せない形 (match の腕・入れ子の引数など) の後始末。型は見ないので、受け手が参照のときは
`*` が要る (そちらは先に `ksn fix` が直す)。
"""
import re
OPS={'add':'+','sub':'-','mul':'*'}
CALL=re.compile(r'\.(wrapping|saturating)_(add|sub|mul|neg|shl|shr)\(')
PREC={'+':1,'-':1,'*':2}
def match_close(s,i):
    d=0
    while i<len(s):
        c=s[i]
        if c in '([{': d+=1
        elif c in ')]}':
            d-=1
            if d==0: return i
        i+=1
    return -1
def recv_start(s,e):
    i=e
    while i>0:
        c=s[i-1]
        if c in ')]':
            d=0;j=i-1
            while j>=0:
                if s[j] in ')]': d+=1
                elif s[j] in '([':
                    d-=1
                    if d==0: break
                j-=1
            i=j
            continue
        if c.isalnum() or c in '_.&': i-=1;continue
        if c=='*': i-=1;break
        break
    return i
def conv(s):
    gen={}
    while True:
        ms=list(CALL.finditer(s))
        if not ms: return s
        pick=None
        for m in ms:
            o=m.end()-1;c=match_close(s,o)
            if c<0: return s
            if not CALL.search(s[o+1:c]): pick=(m,o,c);break
        if not pick: return s
        m,o,c=pick
        kind='Wrapping' if m.group(1)=='wrapping' else 'Saturating'
        op=m.group(2)
        rs=recv_start(s,m.start())
        recv=s[rs:m.start()]
        arg=s[o+1:c]
        if recv in gen: inner,prec=gen[recv]
        else:
            r=recv
            if r.startswith('(') and r.endswith(')') and match_close(r,0)==len(r)-1: r=r[1:-1]
            inner,prec='core.num.%s.new(%s)'%(kind,r),3
        if op=='neg':
            x=inner if prec==3 else '('+inner+')'
            new='(-%s).get()'%x; gen[new]=('-'+x,3)
            s=s[:rs]+new+s[c+1:];continue
        if op in('shl','shr'):
            sym='<<' if op=='shl' else '>>'
            l=inner if prec>=3 else '('+inner+')'
            e='%s %s %s'%(l,sym,arg);p=0
        else:
            sym=OPS[op];p=PREC[sym]
            l=inner if (prec>=3 or prec>p or (prec==p)) else '('+inner+')'
            e='%s %s core.num.%s.new(%s)'%(l,sym,kind,arg.strip())
        new='(%s).get()'%e
        gen[new]=(e,p)
        s=s[:rs]+new+s[c+1:]


def fallback(path):
    """ファイルに `wrapping_*` / `saturating_*` が残っていれば書き換える。書き換えたら True。"""
    s = open(path).read()
    n = conv(s)
    if n != s:
        open(path, "w").write(n)
    return n != s
