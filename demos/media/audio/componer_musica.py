import mido,random,subprocess,sys
from mido import Message,MidiFile,MidiTrack,MetaMessage
T=480
class Song:
    def __init__(s,bpm): s.ev=[];s.bpm=bpm
    def prog(s,ch,p,vol=100,pan=64,rev=60,cho=0):
        for m in (Message('program_change',channel=ch,program=p),Message('control_change',channel=ch,control=7,value=vol),Message('control_change',channel=ch,control=10,value=pan),Message('control_change',channel=ch,control=91,value=rev),Message('control_change',channel=ch,control=93,value=cho)): s.ev.append((0,0,m))
    def n(s,ch,note,t,d,v=90):
        v=max(1,min(127,int(v+random.uniform(-5,5)))); t0=max(0,int((t+random.uniform(-.008,.008))*T)); s.ev.append((t0,1,Message('note_on',channel=ch,note=note,velocity=v))); s.ev.append((t0+max(20,int(d*T)),0,Message('note_off',channel=ch,note=note)))
    def save(s,name,tail=4):
        f=MidiFile(ticks_per_beat=T);tr=MidiTrack();f.tracks.append(tr);tr.append(MetaMessage('set_tempo',tempo=mido.bpm2tempo(s.bpm)));l=0
        for t,_,m in sorted(s.ev,key=lambda e:(e[0],e[1])): tr.append(m.copy(time=t-l));l=t
        f.save(name+'.mid'); subprocess.run(['fluidsynth','-ni','-q','-g','0.7','-r','48000','-F',name+'.wav','/usr/share/sounds/sf2/FluidR3_GM.sf2',name+'.mid'],check=True)
def drum(s,bar,pat,v=85):
    for k,line in pat.items():
        for i,c in enumerate(line):
            if c!='.': s.n(9,k,bar*4+i*4/len(line),.1,v*(1.15 if c=='X' else .8 if c=='x' else .5))
random.seed(7)
# 1. Viaje: 84 bpm, piano + strings + acoustic bass, grows. 24 bars = 68.6 s
s=Song(84);s.prog(0,0,96,58,70);s.prog(1,48,62,70,90);s.prog(2,32,92,64,30);s.prog(3,46,70,90,80);s.prog(4,73,66,50,90);s.prog(5,89,50,64,90)
ch=[(50,[62,66,69,73]),(47,[59,62,66,69]),(43,[59,62,67,71]),(45,[57,61,64,69])]
mel=[78,81,76,78,74,76,73,74,78,81,85,83,81,78,76,74]
for b in range(24):
    root,c=ch[b%4]
    arp=[c[0],c[1],c[2],c[3],c[2]+12 if b%2 else c[1]+12,c[3],c[2],c[1]]
    for i,n in enumerate(arp): s.n(0,n,b*4+i*.5,.9,58+min(b,12)*1.6)
    s.n(0,root-12 if root>45 else root,b*4,3.8,62)
    if b>=4:
        for n in c[:3]: s.n(1,n,b*4,3.95,42+min(b,14)*1.5)
        s.n(5,c[0]-12,b*4,3.95,45)
    if b>=8: s.n(2,root-12,b*4,1.9,84);s.n(2,root-12+7,b*4+2.5,1.2,70)
    if 8<=b<22 and b%2==0:
        k=(b//2)%4*4
        for i,(o,d) in enumerate([(0,1.5),(1.5,.5),(2,2),(4,3.5)]): s.n(4 if b>=12 else 3,mel[(k+i)%16],b*4+o,d,72)
    if b>=12 and b<22: drum(s,b,{36:'X.....x.X.......',38:'....x.......x...',42:'x.x.x.x.x.x.x.x.'},66)
    if b in(11,15,19): drum(s,b,{49:'.......x'},50)
s.n(0,50,96,6,70);[s.n(0,n,96+.06*i,6,60) for i,n in enumerate([62,66,69,74,78])];[s.n(1,n,96,6,48) for n in(50,62,66,69)];s.save('musica_viaje')
# 2. 3D: 118 bpm electronic. 28 bars = 57 s
s=Song(118);s.prog(0,81,62,64,40,40);s.prog(1,90,58,64,80,60);s.prog(2,38,104,64,10);s.prog(3,80,48,90,70);s.prog(4,5,76,40,60,40)
ch=[(45,[57,60,64,67]),(41,[57,60,65,69]),(48,[55,60,64,67]),(43,[55,59,62,67])]
for b in range(28):
    r,c=ch[b%4]; full=8<=b<16 or 20<=b<27
    for i in range(16):
        if b>=2: s.n(4,(c*2)[(i*3)%4]+12*((i//4)%2),b*4+i*.25,.22,50+(i%4==0)*18)
    if b>=4:
        for i in range(8): s.n(2,r-12+(12 if i%4==3 else 0),b*4+i*.5+(.25 if full else 0),.2,92)
        for n in c[:3]: s.n(1,n,b*4,3.9,58)
    if full:
        drum(s,b,{36:'X...X...X...X...',39:'....x.......x...',42:'..x...x...x...x.',46:'..o...o...o...o.'},88)
        for t,n,d in [(0,c[2]+12,.7),(.75,c[1]+12,.7),(1.5,c[3]+12,1),(2.5,c[2]+12,.45),(3,c[0]+12,.9)]: s.n(0,n,b*4+t,d,70)
    elif b>=4: drum(s,b,{36:'X.......X.......',42:'x.x.x.x.x.x.x.x.'},70)
    if b in(7,19): drum(s,b,{38:'........x.x.xxxx'},80)
    if b in(8,20): drum(s,b,{49:'X.......'},80)
for n in(33,45,57,60,64): s.n(1,n,112,5,70)
s.n(9,49,112,1,90);s.save('musica_3d')
# 3. Tutorial: lo-fi 88 bpm, soft electric piano. 36 bars = 98 s
s=Song(88);s.prog(0,4,84,60,50,50);s.prog(1,33,92,64,10);s.prog(2,11,54,85,80);s.prog(3,89,40,64,80)
ch=[(53,[57,60,64,67]),(52,[55,59,62,67]),(50,[53,57,60,64]),(48,[55,59,62,64])]
for b in range(36):
    r,c=ch[b%4]
    for t,d in[(0,1.4),(1.75,.8),(2.75,1.1)]:
        for n in c: s.n(0,n,b*4+t,d,52)
    s.n(3,c[0],b*4,3.9,40)
    if b>=2:
        for t,o in[(0,0),(1.5,0),(2.5,7),(3.5,12)]: s.n(1,r-24+o+12,b*4+t,.5,80)
        drum(s,b,{36:'X.....x...x.....',38:'....x.......x..o',42:'x.xox.x.x.xox.x.'},56)
    if b%4==3 and b>4:
        for i,n in enumerate([79,76,74,72]): s.n(2,n,b*4+1+i*.5,.9,56)
for n in(41,57,60,64,67,72): s.n(0,n,144,5,56)
s.save('musica_tutorial')
