const fs=require('fs'),{PNG}=require('pngjs');const dir=process.argv[2];
const files=fs.readdirSync(dir).filter(f=>f.endsWith('.png')).sort();
const px=(im,x,y)=>{const k=(y*im.width+x)*4;return [im.data[k],im.data[k+1],im.data[k+2]].join(',')};
const im0=PNG.sync.read(fs.readFileSync(dir+'/'+files[0]));const BG=px(im0,2,2);
let comp=null;{const im=PNG.sync.read(fs.readFileSync(dir+'/f013.png'));comp=px(im,500,470);}
console.log('bg',BG,'composer',comp);let bad=0,rowsChecked=0;
for(const f of files){const im=PNG.sync.read(fs.readFileSync(dir+'/'+f));
 for(let y=0;y<im.height;y++){ if(px(im,900,y)!==comp) continue; rowsChecked++;
  let first=-1,last=-1;for(let x=0;x<im.width;x++){if(px(im,x,y)!==BG){if(first<0)first=x;last=x;}}
  let holes=0;for(let x=first;x<=last;x++) if(px(im,x,y)===BG) holes++;
  if(first!==12||last!==971||holes){bad++; if(bad<10) console.log(f,y,first,last,holes);} }}
console.log('composer pixel rows checked',rowsChecked,'bad',bad);
