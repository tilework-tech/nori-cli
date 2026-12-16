const fs=require('fs'),{GifReader}=require('omggif'),{PNG}=require('pngjs');
const [,,file,outdir]=process.argv;const buf=fs.readFileSync(file);const g=new GifReader(buf);
const W=g.width,H=g.height,n=g.numFrames();console.log(JSON.stringify({W,H,n,loop:g.loopCount()}));
fs.mkdirSync(outdir,{recursive:true});
let canvas=Buffer.alloc(W*H*4),t=0;const meta=[];
for(let i=0;i<n;i++){const fi=g.frameInfo(i);const prev=fi.disposal===3?Buffer.from(canvas):null;
 const tmp=Buffer.alloc(W*H*4);g.decodeAndBlitFrameRGBA(i,tmp);
 for(let y=fi.y;y<fi.y+fi.height;y++)for(let x=fi.x;x<fi.x+fi.width;x++){const k=(y*W+x)*4;if(tmp[k+3]){tmp.copy(canvas,k,k,k+4);}}
 const p=new PNG({width:W,height:H});canvas.copy(p.data);fs.writeFileSync(`${outdir}/f${String(i).padStart(3,'0')}.png`,PNG.sync.write(p));
 meta.push({i,t:t/100,delay:fi.delay,x:fi.x,y:fi.y,w:fi.width,h:fi.height,disp:fi.disposal,pal:fi.palette_offset!==null&&fi.palette_offset!==undefined?fi.palette_offset:null});t+=fi.delay;
 if(fi.disposal===2){for(let y=fi.y;y<fi.y+fi.height;y++)canvas.fill(0,(y*W+fi.x)*4,(y*W+fi.x+fi.width)*4);} if(prev)prev.copy(canvas);}
fs.writeFileSync(`${outdir}/meta.json`,JSON.stringify(meta));console.log('total s',t/100);
