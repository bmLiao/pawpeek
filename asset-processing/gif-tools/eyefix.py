from PIL import Image,ImageDraw,ImageFilter;import numpy as np,sys
a=np.array(Image.open('fixed3.png')).astype(float)
R=3;cell=lambda c:a[R*208:(R+1)*208,c*192:(c+1)*192]
dst=cell(4);best=None
X0,X1,Y0,Y1=104,160,84,136;EX0,EX1,EY0,EY1=117,146,95,121   # 比對範圍、眼睛範圍
ring=np.ones((208,192),bool);ring[:]=False;ring[Y0:Y1,X0:X1]=True;ring[EY0:EY1,EX0:EX1]=False
for donor in [int(x) for x in sys.argv[1:]]:
  src=cell(donor)
  for dy in range(-15,16):
    for dx in range(-15,16):
      s=np.roll(np.roll(src,dy,0),dx,1);e=((s[...,:3]-dst[...,:3])**2)[ring].mean()
      if best is None or e<best[0]: best=(e,donor,dx,dy)
print('最佳',best)
e,donor,dx,dy=best;s=np.roll(np.roll(cell(donor),dy,0),dx,1)
m=Image.new('L',(192,208),0);ImageDraw.Draw(m).ellipse([EX0,EY0,EX1,EY1],fill=255);m=np.array(m.filter(ImageFilter.GaussianBlur(2)))/255.
m=m[...,None];new=dst*(1-m)+s*m
a[R*208:(R+1)*208,4*192:5*192]=new
Image.fromarray(a.round().clip(0,255).astype(np.uint8)).save('fixed4.png')
