"""Ausschnitte für das Ziffernmodell: svg/*.svg (ziffern_svg.cjs) → syn.npz, echte Streifen → echt.npz.

Aufruf: ziffern_ausschnitte.py olimpic-1.0-scanned/samples streifen_a streifen_b … (Ordner von echte_streifen.py)"""
import sys
import re,glob,subprocess,numpy as np,cv2,random,json,os,xml.etree.ElementTree as ET
CL=[0,2,3,4,5,6,7,8,9,12,16]; W,H=36,28   # Rohausschnitt, das Netz sieht mitten daraus 32×24
rnd=random.Random(1); np.random.seed(1); X=[];Y=[];G=[]
XL='{http://www.w3.org/1999/xlink}href'; S='{http://www.w3.org/2000/svg}'
def cut(im,cx,cy):
    x,y=int(round(cx-W/2)),int(round(cy-H/2)); p=cv2.copyMakeBorder(im,H,H,W,W,cv2.BORDER_CONSTANT,value=255); return p[y+H:y+2*H,x+W:x+2*W]
for f in sorted(glob.glob('svg/*.svg')):
    t=open(f).read(); r=ET.fromstring(t); w=float(re.search(r'width="([\d.]+)px',t)[1]); vb=[float(z) for z in re.search(r'viewBox="0 0 ([\d.]+) ([\d.]+)"',t).groups()]
    lines=[]
    for g in r.iter(S+'g'):
        if g.get('class')=='staff':
            ys=[]
            for p in g.findall(S+'path')[:5]:
                n=[float(z) for z in re.findall(r'-?[\d.]+',p.get('d'))]; ys.append(n[1])
            lines=ys; break
    # Verschiebung der Seitenränder
    tr=[g.get('transform') for g in r.iter(S+'g') if g.get('class')=='page-margin'][0]; dx,dy=[float(z) for z in re.findall(r'-?[\d.]+',tr)]
    il=(lines[4]-lines[0])/4; found=[]
    for g in r.iter(S+'g'):
        if g.get('class')!='meterSig': continue
        rows={}
        for u in g.iter(S+'use'):
            c=int(u.get(XL)[1:5],16)-0xE080
            tf=u.get('transform'); 
            if u.get('x'): x,y=float(u.get('x')),float(u.get('y'))
            else: x,y=[float(z) for z in re.findall(r'-?[\d.]+',tf)[:2]]
            rows.setdefault(round(y),[]).append((x,c))
        for y,v in rows.items():
            v.sort(); n=int(''.join(str(c) for _,c in v)); found.append(((v[0][0]+v[-1][0])/2+dx,y+dy,n))
    if len(found)<16: print(f,len(found),found[:2],lines,il)
    for rep in range(5):
        sc=rnd.uniform(7.6,8.5)*3; subprocess.run(['rsvg-convert','-z',str(sc/il*vb[0]/w),'-b','white',f,'-o','/tmp/zz.png'],check=True)
        im=cv2.imread('/tmp/zz.png',0).astype(np.float32); k=im.shape[1]/vb[0]
        a=rnd.random()
        if a<.3: im=cv2.erode(im,np.ones((3,3)))
        elif a<.5: im=cv2.dilate(im,np.ones((2,2)))
        n=cv2.GaussianBlur(np.random.randn(*im.shape).astype(np.float32),(0,0),rnd.choice([1.5,3]))*rnd.choice([60,150,250]); im=cv2.GaussianBlur(im,(0,0),rnd.uniform(.8,2.5))+n*rnd.choice([0,0,1,1])
        if rnd.random()<.5: im=np.where(im<rnd.uniform(110,170),0,255).astype(np.float32)
        im=cv2.resize(np.clip(im,0,255),None,fx=1/3,fy=1/3,interpolation=cv2.INTER_AREA); im=np.clip(im+np.random.randn(*im.shape)*rnd.choice([0,5,12]),0,255).astype(np.uint8); kk=k/3
        for x,y,n in found:
            if n not in CL: continue
            cx,cy=(x+il*.85)*kk,y*kk
            X.append(cut(im,cx+rnd.uniform(-1,1),cy+rnd.uniform(-1,1))); Y.append(CL.index(n)); G.append('syn')
            if rnd.random()<.3: X.append(cut(im,cx+rnd.choice([-1,1])*rnd.uniform(16,50),cy+rnd.uniform(-8,8))); Y.append(0); G.append('syn')
print('syn',len(X))
np.savez_compressed('syn.npz',X=np.array(X),Y=np.array(Y),G=np.array(G))
# echte Streifen
X=[];Y=[];G=[];Q=[]
for d in sys.argv[2:]:
    for l in open(f'{d}/labels.jsonl'):
        r=json.loads(l); k=[b for b in r['boxes'] if b[0]==35]
        if not k: continue
        im=cv2.imread(f'{d}/streifen/'+r['img'],0)
        c=[((b[1]+b[3])/2,(b[2]+b[4])/2) for b in k]; ts=None; piece='q'
        m=re.search(r'samples_(\d+)_p(\d+)_s(\d+)_png',r['img'])
        if m:
            piece=m[1]; p=f'{sys.argv[1]}/{m[1]}/p{m[2]}-s{m[3]}.musicxml'
            if os.path.exists(p):
                ts=[]
                for part in ET.parse(p).getroot().findall('part')[:1]:
                    for x in part.iter('time'):
                        z=(int(x.findtext('beats') or 0),int(x.findtext('beat-type') or 0),x.get('symbol'))
                        if z[2] is None: ts.append(z[:2])
                xs=sorted(set(c)); pairs=[]
                for a in xs:
                    if a[1]<64:
                        b=[q for q in xs if q[1]>=64 and abs(q[0]-a[0])<6]
                        if b: pairs.append((a,b[0]))
                if len(pairs)==len(ts):
                    for (a,b),t in zip(pairs,ts):
                        for q,n in ((a,t[0]),(b,t[1])):
                            if n in CL:
                                for _ in range(3): X.append(cut(im,q[0]+rnd.uniform(-1,1),q[1]+rnd.uniform(-1,1))); Y.append(CL.index(n)); G.append(piece)
        else:
            for q in c: Q.append(cut(im,*q))
        for _ in range(3):
            b=rnd.choice(r['boxes'])
            if b[0]!=35 and all(abs((b[1]+b[3])/2-q[0])>9 for q in c) and piece!='q': X.append(cut(im,(b[1]+b[3])/2,(b[2]+b[4])/2)); Y.append(0); G.append(piece)
print('echt',len(X),np.bincount(Y,minlength=len(CL)),'q',len(Q)); np.savez_compressed('echt.npz',X=np.array(X),Y=np.array(Y),G=np.array(G),Q=np.array(Q))
