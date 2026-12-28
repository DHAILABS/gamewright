"""Capture the gallery with the Gamewright CLI and encode a six-shot turntable reel."""
from pathlib import Path
import argparse
import json
import shutil
import subprocess as sp
import tempfile
import zipfile

HERE=Path(__file__).resolve().parent
ROOT=HERE.parents[1]
EX=ROOT/'examples/materialx'
VIEW=ROOT/'tools/world-viewer'
CAT=json.loads((HERE/'catalog.json').read_text())
CHANGES=json.loads((EX/'variants.json').read_text())

def variants(bin):
    for slug, *rest in CAT:
        for num,(name,patch) in enumerate(CHANGES[slug],1):
            stem=f'{slug}-{num}'
            xml=sp.check_output([bin,'edit',EX/(slug+'.mtlx'),'-'],
                                input=json.dumps({'nodes':patch}),text=True)
            yield slug,stem,name,xml

def samples(bin,dest):
    with tempfile.TemporaryDirectory() as folder:
        tmp=Path(folder)
        for slug,stem,name,xml in variants(bin):
            shape,angle=next(x[3:5] for x in CAT if x[0]==slug)
            path=tmp/(stem+'.mtlx')
            path.write_text(xml)
            run(bin,'preview',path,'--shape',shape,'--angle',str(angle),'--width','1440','--height','1440','-s',tmp/'print.png')
            ff('-i',tmp/'print.png','-vf','scale=900:900:flags=lanczos','-q:v','3',dest/(stem+'.jpg'))

def run(*args):
    sp.run(args,check=True)

def ff(*args):
    run('ffmpeg','-v','error','-y',*args)

def capture(bin, dest):
    with tempfile.TemporaryDirectory() as folder:
        temp=Path(folder)
        for slug,_,_,shape,angle,*_ in CAT:
            print('Photographing',slug,flush=True)
            run(bin,'preview',EX/(slug+'.mtlx'),'--shape',shape,'--angle',str(angle),'--width','2400','--height','2400','-s',temp/'print.png')
            ff('-i',temp/'print.png','-vf','scale=1200:1200:flags=lanczos','-q:v','2',dest/(slug+'.jpg'))

def movie(bin,dest):
    with tempfile.TemporaryDirectory() as folder:
        temp=Path(folder)
        clips=[]
        for key in ('pelagic','jade','aurora','caldera','astrolabe','midnight'):
            slug,_,_,shape,angle,*_=next(row for row in CAT if row[0]==key)
            print('Filming',slug,flush=True)
            run(bin,'preview',EX/(slug+'.mtlx'),'--shape',shape,'--angle',str(angle),'--width','1920','--height','1080','--frames','72','--fps','24','--turns','0.26','--zoom','1.07','-s',temp/'sequence')
            clip=temp/(slug+'.mp4')
            ff('-framerate','24','-i',temp/'sequence/%04d.png','-vf','scale=1280:720:flags=lanczos','-an','-c:v','libx264','-threads','3','-crf','17','-pix_fmt','yuv420p',clip)
            clips.append("file '"+str(clip)+"'")
        (temp/'list').write_text('\n'.join(clips)+'\n')
        ff('-f','concat','-safe','0','-i',temp/'list','-c','copy','-movflags','+faststart',dest/'studies.mp4')

def page(bin,dest):
    data=[]
    extra={}
    with tempfile.TemporaryDirectory() as folder:
        for slug,stem,name,xml in variants(bin):
            path=Path(folder)/(stem+'.mtlx')
            path.write_text(xml)
            src=sp.check_output([bin,'compile',path],text=True)
            report=json.loads(sp.check_output([bin,'inspect',path]))
            extra.setdefault(slug,[]).append([stem,name,xml,src,report])
    for entry in CAT:
        file=EX/(entry[0]+'.mtlx')
        report=json.loads(sp.check_output([bin,'inspect',file]))
        src=sp.check_output([bin,'compile',file],text=True)
        data.append([entry,report,src,file.read_text(),extra[entry[0]]])
    template=(HERE/'gallery.html').read_text()
    template=template.replace('@@CAT@@',json.dumps(data,ensure_ascii=False).replace('</','<\\/'))
    template=template.replace('@@STUDIO@@',json.dumps((VIEW/'src/materialx/studio.wgsl').read_text()))
    (dest/'index.html').write_text(template)
    shutil.copyfile(ROOT/'site/public/mark.svg',dest/'mark.svg')
    for f in ('Inter.woff2','Inter-license.txt'):
        shutil.copyfile(ROOT/'tools/engine-guide'/f,dest/f)
    with zipfile.ZipFile(dest/'Gamewright-MaterialX.zip','w',zipfile.ZIP_DEFLATED) as z:
        for group in extra.values():
            for stem,_,xml,_,_ in group: z.writestr(stem+'.mtlx',xml)
        for f in sorted(EX.glob('*')):
            if f.is_file(): z.write(f,f.name)

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('dest',type=Path)
    parser.add_argument('--bin',type=Path,default=VIEW/'target/debug/shader')
    parser.add_argument('--only',choices=('images','movie','page','samples'))
    args=parser.parse_args()
    args.dest.mkdir(exist_ok=True,parents=True)
    for key,fn in [('images',capture),('samples',samples),('movie',movie),('page',page)]:
        if args.only is None or args.only==key: fn(args.bin,args.dest)
