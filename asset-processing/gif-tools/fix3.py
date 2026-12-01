from PIL import Image;import numpy as np;from scipy import ndimage as nd;from scipy.signal import fftconvolve;import sys
src,dst,S=sys.argv[1],sys.argv[2],float(sys.argv[3])
a=np.array(Image.open(src).convert('RGBA'));al=a[...,3]
core=al>=128;lab,n=nd.label(core,structure=np.ones((3,3)))
sl=nd.find_objects(lab);sz=nd.sum(core,lab,range(1,n+1))
foxes=[i for i in range(n) if sz[i]>=5000];assert len(foxes)==72
cen=lambda s:((s[1].start+s[1].stop)/2,(s[0].start+s[0].stop)/2)
foxes.sort(key=lambda i:cen(sl[i])[1]);rows=[sorted(foxes[r*8:r*8+8],key=lambda i:cen(sl[i])[0]) for r in range(9)]
groups={i:[i] for i in foxes}
for i in range(n):
    if i in groups or sz[i]<10: continue
    cx,cy=cen(sl[i])
    cand=[f for f in foxes if cen(sl[f])[0]<=cx+40 and abs(cen(sl[f])[1]-cy)<120] or foxes
    groups[min(cand,key=lambda f:(cen(sl[f])[0]-cx)**2+(cen(sl[f])[1]-cy)**2)].append(i)
CW,CH,PAD=192,208,4;BIG=400
def frame(f):
    m=np.isin(lab,[g+1 for g in groups[f]]);keep=nd.binary_dilation(m,iterations=3)
    ys,xs=np.nonzero(keep);y0,y1,x0,x1=ys.min(),ys.max()+1,xs.min(),xs.max()+1
    crop=a[y0:y1,x0:x1].copy();crop[~keep[y0:y1,x0:x1]]=0
    body=(lab[y0:y1,x0:x1]==f+1).astype(np.uint8)*255
    im=Image.fromarray(crop);w,h=round(im.width*S),round(im.height*S)
    im=im.resize((w,h),Image.LANCZOS);bm=np.array(Image.fromarray(body).resize((w,h),Image.BILINEAR))/255.
    # 放到大畫布中央（以外框中心），回傳 RGBA 畫布與身體遮罩
    C=np.zeros((BIG,BIG,4),np.uint8);B=np.zeros((BIG,BIG));ox,oy=(BIG-w)//2,(BIG-h)//2
    C[oy:oy+h,ox:ox+w]=np.array(im);B[oy:oy+h,ox:ox+w]=bm;return C,B
def shift(X,dx,dy): return np.roll(np.roll(X,dy,0),dx,1)
def bottom(B): return np.nonzero(B.any(1))[0].max()
FB=BIG//2+60   # 大畫布上的腳底基準線
rowsF=[]
for r,row in enumerate(rows):
    fr=[frame(f) for f in row]
    # 1) 垂直：每格身體最底（腳底）對齊到同一條線
    fr=[(shift(C,0,FB-bottom(B)),shift(B,0,FB-bottom(B))) for C,B in fr]
    # 2) 水平：只找左右位移，讓身體疊合最多（先對第 0 格，再對平均身形）
    def hx(ref,B):
        cc=fftconvolve(ref,B[::-1,::-1],mode='same');return int(np.argmax(cc[BIG//2]))-BIG//2
    ref=fr[0][1];fr=[(shift(C,hx(ref,B),0),shift(B,hx(ref,B),0)) for C,B in fr]
    ref=np.mean([B for _,B in fr],0);fin=[shift(C,hx(ref,B),0) for C,B in fr]
    assert all(bottom(F[...,3]>=128) <= FB+12 for F in fin)
    rowsF.append(fin)
# 全張共用同一條腳底線：上下用全部 72 格的聯集置中；左右每列各自置中
Uall=np.any([F[...,3]>8 for fin in rowsF for F in fin],0);ys=np.nonzero(Uall.any(1))[0]
uh=ys.max()+1-ys.min();assert uh<=CH-2*PAD,uh;y0=ys.min()-(CH-uh)//2
print('腳底線在格內 y =',FB-y0,'全張內容高',uh)
out=np.zeros((CH*9,CW*8,4),np.uint8)
for r,fin in enumerate(rowsF):
    xs=np.nonzero(np.any([F[...,3]>8 for F in fin],0).any(0))[0];uw=xs.max()+1-xs.min();assert uw<=CW-2*PAD,(r,uw)
    x0=xs.min()-(CW-uw)//2
    for c,F in enumerate(fin): out[r*CH:(r+1)*CH,c*CW:(c+1)*CW]=F[y0:y0+CH,x0:x0+CW]
Image.fromarray(out).save(dst,optimize=True)
