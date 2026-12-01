from PIL import Image;import numpy as np;from scipy import ndimage as nd;import sys
import os;SRC=os.path.join(os.path.dirname(os.path.abspath(__file__)),'..','fox_row_{}.png');OUT=sys.argv[1];FILL=float(sys.argv[2]) if len(sys.argv)>2 else 0.9
CW,CH=192,208
# 動態列（走路、跳躍、接球）用身形疊合；其餘靜態列以後腳／屁股為錨點
MOVING={2,3,5}
# 逐格人工標定：後腳底位置（在自動疊合後的格內 x，放大 6 倍目測），每格平移到該列中位數
# 4 拖曳＝後腳與前腳間三角縫；6 等待＝後腳掌中心；7 工作中＝三角縫
HIND={4:[94,95,94,91,94,94],6:[70,79.5,77.5,79.5,84.5,78,82,79],7:[100,101,101,100,101.7,99]}
LOW=float(sys.argv[4]) if len(sys.argv)>4 else 0.3
def load(i):
    a=np.array(Image.open(SRC.format(i)).convert('RGB')).astype(float);lum=a.max(2)
    fg=lum>30
    lab,n=nd.label(fg,structure=np.ones((3,3)));sl=nd.find_objects(lab);sz=nd.sum(fg,lab,range(1,n+1))
    foxes=sorted([k for k in range(n) if sz[k]>1500],key=lambda k:sl[k][1].start)
    cen=lambda k:((sl[k][1].start+sl[k][1].stop)/2,(sl[k][0].start+sl[k][0].stop)/2)
    groups={k:[k] for k in foxes}
    for k in range(n):
        if k in groups or sz[k]<6: continue
        if sl[k][1].stop>=a.shape[1]-1 or sl[k][1].start<=0: continue  # 貼著原圖邊緣（被切掉）的裝飾直接丟掉
        x0,x1=sl[k][1].start,sl[k][1].stop
        gap=lambda f:max(sl[f][1].start-x1,x0-sl[f][1].stop,0)
        groups[min(foxes,key=gap)].append(k)
    frames=[]
    for f in foxes:
        m=np.isin(lab,[g+1 for g in groups[f]]);m=nd.binary_fill_holes(m)
        soft=nd.binary_dilation(m,iterations=2)
        alpha=np.where(m,1.0,0.0)
        edge=soft&~m;alpha[edge]=np.clip((lum[edge]-6)/30,0,1)
        # 外框邊緣：從黑底解預乘，避免黑邊
        rgb=a.copy();sel=edge&(alpha>0);rgb[sel]=np.clip(a[sel]/alpha[sel,None],0,255)
        ys,xs=np.nonzero(soft);y0,y1,x0,x1=ys.min(),ys.max()+1,xs.min(),xs.max()+1
        rgba=np.dstack([rgb,alpha*255])[y0:y1,x0:x1];rgba[~soft[y0:y1,x0:x1]]=0
        body=(lab==f+1)[y0:y1,x0:x1]
        frames.append((rgba.astype(np.uint8),body))
    return frames
rows=[load(i) for i in range(9)]
def hind_x(im,b,y0,bot):
    # 後腳底：貼地最底下幾 px 內，最左邊的深棕色腳掌，取其中心當地面錨點（尾巴是橘白色不會被選到）
    h=max(5,int((bot-np.nonzero(b.any(1))[0].min())*BAND));y0=bot-h
    R,G,B,A=[im[y0:bot+1,:,k].astype(int) for k in range(4)]
    dark=(A>160)&(R<200)&(G<90)&(B<80)&(R>1.6*G)&b[y0:bot+1]
    lab,n=nd.label(dark,np.ones((3,3)))
    sz=nd.sum(dark,lab,range(1,n+1)) if n else [];ok=[k for k in range(n) if sz[k]>=8]
    if not ok: return np.nonzero(b[y0:bot+1].any(0))[0].min()   # 沒有腳（睡覺）：用貼地最左點
    k=min(ok,key=lambda k:nd.find_objects(lab)[k][1].start);sl=nd.find_objects(lab)[k][1]
    return (sl.start+sl.stop)/2
# 以身體高度的中位數把各列縮成一樣大（第 1 列是捲起來睡覺，用第 2 列當基準換算）
def bh(b): ys=np.nonzero(b.any(1))[0];return ys.max()-ys.min()
small=np.median([bh(b) for r in (1,2,3,5,6) for _,b in rows[r]]);big=np.median([bh(b) for r in (4,7,8) for _,b in rows[r]])
rel=[1.0 if len(r)==8 else 100/194 for r in rows]
print('big rows rel scale',rel[4])
# 先用 rel 縮，量最大內容，再決定全張倍率
def scaled(img,s,res=Image.LANCZOS): return Image.fromarray(img).resize((max(1,round(img.shape[1]*s)),max(1,round(img.shape[0]*s))),res)
# 計算全張倍率：要讓每格內容（含裝飾）塞得下
maxw=max(f[0].shape[1]*rel[r] for r,row in enumerate(rows) for f in row)
maxh=max(f[0].shape[0]*rel[r] for r,row in enumerate(rows) for f in row)
G=min(CW*FILL/maxw,CH*FILL/maxh);print('global',G,'maxw',maxw,'maxh',maxh)
sheet=np.zeros((CH*9,CW*8,4),np.uint8)
BIG=600
placed=[]
for r,row in enumerate(rows):
    s=rel[r]*G;canv=[]
    for img,body in row:
        im=np.array(scaled(img,s));b=np.array(scaled((body*255).astype(np.uint8),s,Image.BILINEAR))>127
        canv.append((im,b))
    # 每格：腳底（身體最低點）對齊；左右用身形遮罩互相關找重疊最多的位置（先對第 0 格，再對平均身形）
    from scipy.signal import fftconvolve
    P=400
    def put(b,bot):
        M=np.zeros((P,P));h,w=b.shape;oy=P//2+60-bot;ox=(P-w)//2;M[oy:oy+h,ox:ox+w]=b;return M,ox
    def hx(ref,M):
        cc=fftconvolve(ref,M[::-1,::-1],mode='same');return int(np.argmax(cc[P//2]))-P//2
    items=[]
    for im,b in canv:
        bot=np.nonzero(b.any(1))[0].max();M,ox=put(b.astype(float),bot);items.append([im,bot,ox,M])
    ref=items[0][3]
    for it in items: d=hx(ref,it[3]);it[2]+=d;it[3]=np.roll(it[3],d,1)
    ref=np.mean([it[3] for it in items],0)
    for it in items: d=hx(ref,it[3]);it[2]+=d;it[3]=np.roll(it[3],d,1)
    # 回傳時用「畫布中心 - ox」當作對齊點 cx
    if r not in MOVING:
        # 靜態列：只用身體下方 LOW 比例（屁股、後腳、貼地尾巴）做疊合，抬起的前腳與頭上特效不影響位置
        def low(M):
            ys=np.nonzero(M.any(1))[0];t,bt=ys.min(),ys.max();L=M.copy();L[:bt-int((bt-t)*LOW)]=0;return L
        for it in items: it[3]=low(it[3])
        ref=items[0][3]
        for it in items: d=hx(ref,it[3]);it[2]+=d;it[3]=np.roll(it[3],d,1)
        ref=np.mean([it[3] for it in items],0)
        for it in items: d=hx(ref,it[3]);it[2]+=d;it[3]=np.roll(it[3],d,1)
    out=[(im,bot,P//2-ox) for im,bot,ox,M in items]
    if r in HIND:
        tgt=float(np.median(HIND[r]));out=[(im,bot,cx+(x-tgt)) for (im,bot,cx),x in zip(out,HIND[r])]
    placed.append(out)
# 全張共同腳底線：讓所有內容上下置中
tops=[bot-0 for row in placed for im,bot,cx in row]
above=max(bot for row in placed for im,bot,cx in row)            # 腳底以上最高
below=max(im.shape[0]-1-bot for row in placed for im,bot,cx in row)
FOOT=round((CH-(above+below))/2+above);print('foot line',FOOT)
for r,row in enumerate(placed):
    # 每列水平：先以腳中心對齊，再把整列聯集置中
    L=min(-cx for im,bot,cx in row);R=max(im.shape[1]-cx for im,bot,cx in row)
    X=round((CW-(R-L))/2-L)
    for c,(im,bot,cx) in enumerate(row):
        ox=c*CW+X-round(cx);oy=r*CH+FOOT-bot
        h,w=im.shape[:2]
        assert ox>=c*CW and ox+w<=(c+1)*CW and oy>=r*CH and oy+h<=(r+1)*CH,(r,c,ox-c*CW,w,oy-r*CH,h)
        sheet[oy:oy+h,ox:ox+w]=im
# 人工覆蓋：(列, 來源格) → 目標格（皆從 0 起算）。第四列第 4 張蓋到第 7 張
COPY=[(3,3,6)]
for r,src,dst in COPY:
    sheet[r*CH:(r+1)*CH,dst*CW:(dst+1)*CW]=sheet[r*CH:(r+1)*CH,src*CW:(src+1)*CW]
Image.fromarray(sheet).save(OUT);print('saved',OUT,sheet.shape)
