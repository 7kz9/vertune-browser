from __future__ import annotations

"""Generate Vertune Setup artwork. Only the supplied project icon is reused."""
import argparse
from math import cos, exp, pi, sin
from pathlib import Path
from random import Random

from PIL import Image, ImageDraw, ImageFilter

def ribbon(w: int, h: int, icon_path: Path, header: bool) -> Image.Image:
    zoom = 2
    W, H = w * zoom, h * zoom
    im = Image.new("RGB", (W, H))
    pix = im.load()
    for y in range(H):
        v = (y + .5) / H
        for x in range(W):
            u = (x + .5) / W
            spot = exp(-((u - .61)**2 * 6 + (v - .45)**2 * 9))
            dusk = exp(-((u - .09)**2 * 8 + (v - .96)**2 * 7))
            pix[x,y] = (round(13 + 36*spot - 3*dusk),
                        round(17 + 10*spot + 9*dusk),
                        round(39 + 61*spot + 17*dusk))
    lights = Image.new("RGBA", (W, H))
    d = ImageDraw.Draw(lights)
    def xy(x, y):
        return (round(x*W), round(y*H))
    for k in range(13):
        pts = [xy(i/200, .64 + .09*sin(i*pi/80) - .39*i/200 + (k-7)*.026 +
                     .024*cos(i*pi/55+k*.43)) for i in range(-1,202)]
        d.line(pts, fill=(173,144,255,12 if k%4 else 32), width=zoom)
    rnd = Random(31)
    for k in range(43 if not header else 23):
        x,y = xy(rnd.uniform(.07,.96),rnd.uniform(.07,.94))
        r = (2 if k % 9 == 0 else 1)*zoom
        d.ellipse((x-r,y-r,x+r,y+r),fill=(191,181,255,60 if k%9 else 107))
    center = (.73,.50) if header else (.50,.43)
    cx,cy=xy(*center)
    scale = H*.43 if header else W*.47
    radius = scale*.72
    for i in range(3):
        length=radius*(1.15+.29*i)
        rr=(length,length*.66)
        pts=[(cx+cos(q*pi/96)*rr[0]*.94+sin(q*pi/96)*rr[1]*.34,
              cy-cos(q*pi/96)*rr[0]*.34+sin(q*pi/96)*rr[1]*.94)
             for q in range(193)]
        d.line(pts,fill=(184,154,255,72-i*19),width=zoom)
    for k in [6, 51, 133]:
        ang=k*pi/96
        r=radius*1.14
        x=cx+cos(ang)*r*.94+sin(ang)*r*.66*.34
        y=cy-cos(ang)*r*.34+sin(ang)*r*.66*.94
        d.ellipse((x-3*zoom,y-3*zoom,x+3*zoom,y+3*zoom),fill=(230,212,255,190))
    im=Image.alpha_composite(im.convert("RGBA"),lights)
    glow=Image.new("RGBA",(W,H)); g=ImageDraw.Draw(glow)
    g.ellipse((cx-radius,cy-radius,cx+radius,cy+radius),fill=(156,105,254,81))
    im=Image.alpha_composite(im,glow.filter(ImageFilter.GaussianBlur(radius*.61)))
    icon = Image.open(icon_path).convert("RGBA")
    size = int(scale)
    icon=icon.resize((size,size),Image.Resampling.LANCZOS)
    im.alpha_composite(icon,(cx-size//2,cy-size//2))
    return im.convert("RGB").resize((w,h),Image.Resampling.LANCZOS)

def main() -> None:
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--icon", type=Path, required=True, help="Vertune's existing windows/vertune.ico")
    p.add_argument("--out", type=Path, default=Path(__file__).parent)
    args=p.parse_args()
    args.out.mkdir(parents=True,exist_ok=True)
    for name,w,h,header in [("wizard",328,628,False),("header",300,114,True)]:
        ribbon(w,h,args.icon,header).save(args.out/f"{name}.bmp", format="BMP")

if __name__=="__main__":
    main()

