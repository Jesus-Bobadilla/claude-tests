"""Sea and whoosh sounds used by the demos, made from filtered noise."""
import numpy as np, subprocess, sys
R=48000; rng=np.random.default_rng(3)
def lp(x,fc):
    # One pole low-pass with a cut-off that can change per sample.
    a=1-np.exp(-2*np.pi*np.broadcast_to(fc,x.shape)/R); y=np.zeros_like(x); s=0.
    for i in range(len(x)): s+=a[i]*(x[i]-s); y[i]=s
    return y
def save(name,l,r):
    x=np.stack([l,r],1); x=x/np.abs(x).max()*.8
    subprocess.run(['ffmpeg','-v','error','-y','-f','f32le','-ar',str(R),'-ac','2','-i','-','-c:a','aac','-b:a','128k',name],input=x.astype('<f4').tobytes(),check=True)
t=np.arange(14*R)/R
def sea(p):
    n=rng.normal(size=t.size); swell=(.5+.5*np.sin(2*np.pi*t/6.3+p))**2.2
    return lp(n,350+2600*swell)*(.15+swell)
save('olas.m4a',sea(0),sea(.5))
t=np.arange(int(1.1*R))/R; e=np.exp(-((t-.5)/.2)**2); n=rng.normal(size=t.size); f=300+6500*e
w=(lp(n,f)-lp(n,f*.25))*e; save('barrido.m4a',w,np.roll(w,90))
