// Notenzeilen mit vielen Taktangaben in allen Notenschriften von Verovio → svg/*.svg (npm install verovio; mkdir svg)
const fs=require('fs');
(async()=>{let tk;
 const M=await import('verovio/wasm');const {VerovioToolkit}=await import('verovio/esm');
 tk=new VerovioToolkit(await M.default());
 const B=[2,3,4,5,6,7,8,9,12,6,3,2,4,9,12],T=[2,4,8,8,4,16,2,8,4];let id=0;
 for(const font of ['Leipzig','Bravura','Leland','Gootville','Petaluma'])for(let r=0;r<24;r++){
  let m='';for(let i=0;i<8;i++){const b=B[(i*7+r*5+i*i)%B.length],t=T[(i*4+r*2+(r>>2))%T.length];
   m+=`<measure number="${i+1}"><attributes><divisions>1</divisions>${i?'':`<key><fifths>${r%7-3}</fifths></key>`}<time><beats>${b}</beats><beat-type>${t}</beat-type></time>${i?'':`<clef><sign>${r%2?'G':'F'}</sign><line>${r%2?2:4}</line></clef>`}</attributes><note><pitch><step>${'CDEFGAB'[(i+r)%7]}</step><octave>${r%2?4:3}</octave></pitch><duration>4</duration><type>whole</type></note></measure>`}
  tk.setOptions({font,pageWidth:4200,pageHeight:900,scale:40,breaks:'none',adjustPageHeight:true,header:'none',footer:'none',spacingLinear:0.05,spacingNonLinear:0.3});
  tk.loadData(`<?xml version="1.0"?><score-partwise version="3.1"><part-list><score-part id="P1"><part-name/></score-part></part-list><part id="P1">${m}</part></score-partwise>`);
  fs.writeFileSync(`svg/${font}_${r}.svg`,tk.renderToSVG(1));}
 console.log('ok')})();
