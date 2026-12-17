// Straight port of BotFace.swift to Canvas 2D.
const rgb=(r,g,b,a=1)=>`rgba(${Math.round(r*255)},${Math.round(g*255)},${Math.round(b*255)},${a})`;
function squircle(x,y,w,h,r){const p=new Path2D(),n=r*1.528665,k=(u)=>u*r; // continuous corner, Apple's published bezier constants
 const L=x,T=y,R=x+w,B=y+h,m=Math.min(1,Math.min(w,h)/2/(1.528665*r)),a=1.528665*m,b=1.08849296*m,c=.86840694*m,d=.63149379*m,e=.07491139*m,f=.16905956*m,g=.37282383*m;
 p.moveTo(L+a*r,T);p.lineTo(R-a*r,T);p.bezierCurveTo(R-b*r,T,R-c*r,T,R-d*r,T+e*r);p.bezierCurveTo(R-g*r,T+f*r,R-f*r,T+g*r,R-e*r,T+d*r);p.bezierCurveTo(R,T+c*r,R,T+b*r,R,T+a*r);
 p.lineTo(R,B-a*r);p.bezierCurveTo(R,B-b*r,R,B-c*r,R-e*r,B-d*r);p.bezierCurveTo(R-f*r,B-g*r,R-g*r,B-f*r,R-d*r,B-e*r);p.bezierCurveTo(R-c*r,B,R-b*r,B,R-a*r,B);
 p.lineTo(L+a*r,B);p.bezierCurveTo(L+b*r,B,L+c*r,B,L+d*r,B-e*r);p.bezierCurveTo(L+g*r,B-f*r,L+f*r,B-g*r,L+e*r,B-d*r);p.bezierCurveTo(L,B-c*r,L,B-b*r,L,B-a*r);
 p.lineTo(L,T+a*r);p.bezierCurveTo(L,T+b*r,L,T+c*r,L+e*r,T+d*r);p.bezierCurveTo(L+f*r,T+g*r,L+g*r,T+f*r,L+d*r,T+e*r);p.bezierCurveTo(L+c*r,T,L+b*r,T,L+a*r,T);p.closePath();return p}
const violet=rgb(.61,.13,1),blue=rgb(.02,.53,1),ink=rgb(.01,.012,.045),indigo='#5e5ce6',cyan='#64d2ff';
function glass(side){const c=document.createElement('canvas');c.width=c.height=side;const g=c.getContext('2d');const s=side/1000;g.scale(s,s);
 const bz=i=>squircle(60+i,155+i,880-2*i,690-2*i,317-i);const lin=(cs,a,b,d,e)=>{const q=g.createLinearGradient(a,b,d,e);cs.forEach((c,i)=>q.addColorStop(i/(cs.length-1),c));return q};
 const band=(i,cs)=>{g.fillStyle=lin(cs,75,650,925,350);g.fill(bz(i))};
 band(0,[violet,'#fff',violet,'#fff',blue,cyan]);band(5,[violet,ink,indigo,ink,blue]);band(15,['#000',ink,'#000']);band(20,[violet,'#fff',blue]);band(23,[ink,'#000',ink]);
 g.clip(bz(23));const light=(x,y,r,c,a)=>{const q=g.createRadialGradient(x,y,0,x,y,r);q.addColorStop(0,c(a));q.addColorStop(1,c(0));g.fillStyle=q;g.fillRect(60,155,880,690)};
 // WebKit has no canvas filter, so blur with a shadow thrown from off-canvas.
 g.save();g.shadowBlur=58*s;g.shadowOffsetX=5000*s;g.lineWidth=49;for(const [x,col] of [[0,[.61,.13,1]],[1,[.02,.53,1]]]){g.save();g.beginPath();g.rect(x?500:0,0,500,1000);g.clip();g.shadowColor=rgb(...col,.75);g.translate(-5000,0);g.strokeStyle='#000';g.stroke(bz(12));g.restore()}g.restore();
 light(750,110,306,a=>`rgba(94,92,230,${a})`,.5);light(250,122,325,a=>rgb(.61,.13,1,a),.5);
 const r=new Path2D('M106 383C245 273 690 235 905 355L890 140L120 140Z');g.clip(r);light(280,136,310,a=>`rgba(255,255,255,${a})`,1);light(530,22,305,a=>`rgba(255,255,255,${a})`,.67);return c}
const cache={};
function drawFace(cv,mood,color,t,level=0){const d=devicePixelRatio,side=Math.round(cv.clientWidth*d);if(cv.width!==side)cv.width=cv.height=side;const g=cv.getContext('2d');g.setTransform(1,0,0,1,0,0);g.clearRect(0,0,side,side);
 const small=cv.clientWidth<=32,gaze=mood==='thinking'?Math.tanh(2*Math.sin(t*2.3)):0,nod=mood==='speaking'?Math.sin(t*5):0,vol=mood==='listening'?level:0;
 const z=1+vol*.055+nod*.008;g.translate(side/2,side/2);g.scale(z,z);g.translate(-side/2,-side/2);g.drawImage(cache[side]??=glass(side),0,0);const s=side/1000;g.scale(s,s);g.translate(48*gaze,(mood==='thinking'?-57:0)+nod*9);
 const closed=mood==='awake'&&t%4.2<.13,alert=mood==='listening',h=closed?32:alert?282+42*vol:254,w=alert?166:148;g.fillStyle=g.strokeStyle=color;g.shadowColor=color;g.shadowBlur=32*s;g.lineCap=g.lineJoin='round';
 for(const x of [316,684]){const e=new Path2D();e.roundRect(x-w/2,500-h/2,w,h,Math.min(h,w)/2);if(x<500&&!closed&&!alert){g.save();g.clip(new Path2D('M195 414L411 465L411 660L195 660Z'));g.fill(e);g.restore();g.lineWidth=small?52:35;g.beginPath();g.moveTo(242,425);g.lineTo(390,460);g.stroke()}else g.fill(e)}
 g.lineWidth=small?53:32;if(mood==='speaking'){const o=33+85*Math.abs(Math.sin(t*10)*Math.cos(t*3.8));const m=new Path2D(`M428 615Q500 635 572 605Q505 ${640+o*1.6} 428 615Z`);g.fill(m);g.stroke(m)}else g.stroke(new Path2D(`M440 632Q512 665 560 ${alert?632:596}`))}
