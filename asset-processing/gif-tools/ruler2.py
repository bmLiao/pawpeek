from PIL import Image,ImageDraw;import sys
im=Image.open(sys.argv[1]);r=int(sys.argv[2]);n=int(sys.argv[3]);Z=6;y0,y1=140,174;x0,x1=40,140
tiles=[]
for c in range(n):
    cell=im.crop((c*192+x0,r*208+y0,c*192+x1,r*208+y1));bg=Image.new('RGBA',cell.size,(255,255,255,255));bg.alpha_composite(cell)
    t=bg.resize(((x1-x0)*Z,(y1-y0)*Z),Image.NEAREST).convert('RGB');d=ImageDraw.Draw(t)
    for x in range(x0,x1,2):
        X=(x-x0)*Z;d.line([(X,0),(X,t.height)],fill=(255,0,0) if x%10==0 else (170,200,255))
        if x%10==0: d.text((X+2,2),str(x),fill=(220,0,0))
    d.text((4,t.height-12),f'f{c}',fill=(0,0,0));tiles.append(t)
out=Image.new('RGB',(tiles[0].width*2,tiles[0].height*((n+1)//2)),(255,255,255))
for i,t in enumerate(tiles): out.paste(t,((i%2)*t.width,(i//2)*t.height))
out.save(sys.argv[4])
