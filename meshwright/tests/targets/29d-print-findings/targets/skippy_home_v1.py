# request: SKIPPY living-room AI assistant, printable modular beer-can enclosure
# purpose: prop
# style: neutral
import math
import meshwright as mw

# All dimensions below are millimetres. Native model axes are X left, Y up, Z front.
N=120
def point(y,r,f,k):
    a=2*math.pi*k/N
    c=math.cos(a)
    rr=min(r,f/c) if c>0 else r
    return (rr*math.sin(a)/1000,y/1000,rr*c/1000)

def shell(name, outer, inner, color, cut=None, floor=False):
    # Matched ring rows, external + internal walls, actual through apertures,
    # edge caps for each cutout, closed floor where specified.
    M=len(outer)
    assert len(inner)==M
    v=[point(*row,k) for row in outer+inner for k in range(N)]
    f=[]; boundary={}
    def a(j,k): return j*N+k%N
    def b(j,k): return (M+j)*N+k%N
    def edge(u,w):
        key=tuple(sorted((u,w)))
        if key in boundary: del boundary[key]
        else: boundary[key]=(u,w)
    for j in range(M-1):
        for k in range(N):
            theta=(k+.5)*360/N
            if theta>180: theta-=360
            ym=(outer[j][0]+outer[j+1][0])/2
            if cut and cut(theta,ym): continue
            q=[a(j,k),a(j,k+1),a(j+1,k+1),a(j+1,k)]
            f.append(q)
            f.append([x+M*N for x in reversed(q)])
            for u,w in zip(q,q[1:]+q[:1]): edge(u,w)
    for u,w in boundary.values():
        # Bottom has its own full floor, not a rim.
        if floor and u<N and w<N: continue
        f.append([w,u,u+M*N,w+M*N])
    if floor:
        low=len(v); v.append((0,outer[0][0]/1000,0))
        high=len(v); v.append((0,inner[0][0]/1000,0))
        for k in range(N):
            f.append([low,a(0,k+1),a(0,k)])
            f.append([high,b(0,k),b(0,k+1)])
    used=sorted({i for face in f for i in face})
    ids={old:new for new,old in enumerate(used)}
    p=mw.cage([v[i] for i in used],[[ids[i] for i in face] for face in f],color=color,name=name)
    return p.place("bottom",at=(0,outer[0][0]/1000,0)).shade("smooth",crease=35)

def inside(rows,t=3):
    return [(y,r-t,f-t) for y,r,f in rows]

def base_cut(a,y):
    # 13 vertical slots, approx 3.1 mm wide and 30 mm high
    speaker=20<y<50 and abs(a)<64 and abs(((a+1.5+6)%12)-6)<1.6
    # rear cable access, 26 mm wide x 16 mm high
    rear=20<y<36 and abs(a)>168
    return speaker or rear

def body_cut(a,y):
    face=137<y<170 and abs(a)<21
    # rear thermal inlet and outlet slots, 6 deg (~6.5 mm) each
    rear=(83<y<110 or 176<y<185) and abs(a)>135 and abs(((a+6)%15)-7.5)<3.1
    return face or rear

def build(seed=0):
    graphite="#29333d"; silver="#b0bbc3"; blue="#5fc8ed"
    base_rows=[(0,62,58),(3,66,62),(7,66,62),(9,64,60),(11,64,60),(13,66,62),(16,66,62),(20,64,60),(36,64,60),(50,64,60),(54,64,60),(58,66,62),(61,66,62),(65,62.4,58.4),(72,62.4,58.4)]
    bi=inside(base_rows); bi[0]=(3,59,55); bi[1]=(4,63,59)
    base=shell("base_speaker_and_cable",base_rows,bi,graphite,base_cut,True)
    body_rows=[(65.5,66,62),(72,66,62),(77,64,60),(83,64,60),(110,64,60),(117,64,60),(119,65.2,61.2),(122,65.2,61.2),(124,64,60),(137,64,60),(170,64,60),(176,64,60),(185,64,60),(190,66,62),(194,66,62)]
    body=shell("main_shell_display_and_vents",body_rows,inside(body_rows),silver,body_cut)
    # Crown is an open cradle. 100 mm mic PCB rests on a 96 mm opening;
    # the 103 mm recess above the ledge accommodates the board.
    crown_out=[(190,62.4,58.4),(194.5,62.4,58.4),(198.5,66,62),(202,66,62),(206,64,60),(209,66,62),(212,66,62),(215,64,60),(219,64,60)]
    crown_in=[(190,59.4,55.4),(194.5,59.4,55.4),(198.5,59,57),(202,56,56),(206,53,53),(209,48,48),(212,48,48),(215,51.5,51.5),(219,51.5,51.5)]
    crown=shell("crown_open_mic_cradle",crown_out,crown_in,graphite)
    # Decorative/light-pipe ring is independent, with radial clearance from crown.
    # Through ring, no blocking of acoustic opening.
    lo=[(215.5,66.6,62.6),(218,67,63),(221,66.6,62.6)]
    li=[(215.5,64.5,60.5),(218,64.5,60.5),(221,64.5,60.5)]
    ring=shell("status_ring_translucent",lo,li,blue)
    # Use four separate printable bodies with intentional assembly clearances.
    return mw.asset("skippy_home_v1",base,body,crown,ring,apart=True,style="neutral",budget=30000,
        print=mw.print(process="fdm",min_wall=1.2,min_detail=0.5,min_gap=0.5,colours=True))
