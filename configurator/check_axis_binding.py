#!/usr/bin/env python3
"""Headless external-user verification of axis binding."""
import hashlib,json,math,os,subprocess,sys,tempfile,time
from contextlib import ExitStack
from pathlib import Path

from check_host import has_reason, isolated_env

def close(a,b,tol=1e-6): return abs(a-b)<=tol
def dot(a,b): return sum(x*y for x,y in zip(a,b))
def norm(a): return math.sqrt(dot(a,a))
def sub(a,b): return [x-y for x,y in zip(a,b)]
def col(m,j): return [m[i][j] for i in range(3)]
def pos(m): return [m[i][3] for i in range(3)]

def run(archive):
 archive=os.path.abspath(archive); outdir=os.path.dirname(archive)
 with tempfile.TemporaryDirectory(prefix='gearlab-axis-') as td, ExitStack() as cleanup:
  env=isolated_env(Path(td))
  check=json.loads(subprocess.check_output(
   ['solidcraft-cli','--plugins-dir',td+'/plugins','plugin','check',archive,'--json'],env=env))
  approval=check['approval']; sha=hashlib.sha256(Path(archive).read_bytes()).hexdigest()
  started=time.time(); report={'archive':archive,'approval':approval,'checks':[]}
  def ok(name,**data): report['checks'].append({'name':name,'ok':True,**data})
  cmd=['solidcraft-cli','--plugins-dir',td+'/plugins','--keep-plugin-approvals','mcp','--headless','--structured','--allow-path',outdir,'--allow-path',td]
  p=cleanup.enter_context(subprocess.Popen(
   cmd,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env=env))
  n=0
  def rpc(method,params={}):
   nonlocal n; n+=1
   p.stdin.write(json.dumps({'jsonrpc':'2.0','id':n,'method':method,'params':params})+'\n'); p.stdin.flush()
   while True:
    line=p.stdout.readline()
    if not line: raise AssertionError(f'MCP closed before reply {n} ({method})')
    r=json.loads(line)
    if 'id' not in r: continue  # Notifications can arrive before a reply.
    assert r['id']==n,r
    break
   if 'error' in r: raise AssertionError(r['error'])
   return r['result']
  def call(name,args={},expect_error=False):
   r=rpc('tools/call',{'name':name,'arguments':args})
   if expect_error: return r
   if r.get('isError'): raise AssertionError(str(r)[:1200])
   return r.get('structuredContent',{}).get('result',r)
  def ex(c,pa={},expect_error=False): return call('execute',{'command':c,'params':pa,'verbose':False},expect_error)
  rpc('initialize',{'protocolVersion':'2024-11-05','capabilities':{},'clientInfo':{'name':'gearlab-axis-check','version':'0.7.0'}})
  p.stdin.write(json.dumps({'jsonrpc':'2.0','method':'notifications/initialized'})+'\n'); p.stdin.flush()
  ex('plugin.install',{'path':archive,'approval':approval,'archive':sha})
  ok('install')
  u=[0,0.6,0.8]
  ex('solid.cylinder',{'radius':4,'height':8,'base':[10,20,30],'axis':u,'body_name':'FixtureA'})
  ex('construct.axis.through_cylinder',{'face':{'face':[14,22.4,33.2]},'name':'PinionAxis'})
  ex('solid.cylinder',{'radius':3,'height':6,'base':[82,23,34],'axis':u,'body_name':'FixtureB'})
  def select(): ex('select.set',{'items':[{'type':'axis','name':'PinionAxis'},{'type':'face','body':'FixtureB','point':[85,24.2,35.6]}]})
  select(); pp=td+'/plugins/gearlab-configurator'
  def bind(): return ex('plugin.run',{'path':pp,'approval':approval,'entry':'bind-axes','params':{'capture_only':True}})['result']['params']
  stale=bind(); ok('capture',center=stale['center_mm'])
  # Deliberately wrong center/layout must be rejected before mutation.
  bad=dict(stale,center_mm=71.0); before=ex('document.inspect',{'bodies':'names','timeline':'summary'})
  r=ex('plugin.run',{'path':pp,'approval':approval,'entry':'spur','params':bad},True)
  assert r.get('isError') and has_reason(str(r), ('the selected axes', 'выбранные оси')),str(r)[:500]
  after=ex('document.inspect',{'bodies':'names','timeline':'summary'})
  assert len(after.get('bodies',[]))==len(before.get('bodies',[])); ok('mismatched_center_rejected')
  # Any authored edit invalidates the captured opaque design token.
  ex('solid.cylinder',{'radius':1,'height':1,'base':[0,0,0],'body_name':'RevisionProbe'})
  r=ex('plugin.run',{'path':pp,'approval':approval,'entry':'spur','params':stale},True)
  assert r.get('isError') and has_reason(
   str(r), ('changed after the axes were selected', 'изменился после выбора осей')),str(r)[:500]
  assert all((b.get('name') if isinstance(b,dict) else b)!='Pinion' for b in ex('document.inspect',{'bodies':'names'})['bodies'])
  ok('stale_token_rejected')
  select(); params=bind()
  bound_preview=ex('plugin.run',{'path':pp,'approval':approval,'entry':'spur','preview':True,'params':dict(params,show_3d_preview=False)})['result']
  assert bound_preview['preview'] is True and bound_preview['preview_geometry'] is True
  assert bound_preview['preview_kind']=='exact_brep'
  assert ex('joint.list')['joints']==[]
  # Unlike the real dialog, this persistent CLI session does not discard the dry run.
  ex('edit.undo')
  assert len(ex('document.inspect',{'bodies':'names'})['bodies'])==3
  select(); params=bind()
  t=time.time(); result=ex('plugin.run',{'path':pp,'approval':approval,'entry':'spur','params':params})['result']; build_ms=(time.time()-t)*1000
  assert close(result['center_mm'],72.0,1e-5) and result['axis_placement']['mode']=='parallel_axes_at_build'
  pin=result['axis_placement']['pinion_matrix']; wheel=result['axis_placement']['wheel_matrix']
  assert norm(sub(col(pin,2),u))<1e-8 and norm(sub(col(wheel,2),u))<1e-8
  delta=sub(pos(wheel),pos(pin)); assert close(norm(delta),72.0,1e-6) and abs(dot(delta,u))<1e-8
  phase=math.pi-math.pi/48
  assert abs(dot(col(wheel,0),col(pin,0))-math.cos(phase))<1e-8 and abs(dot(col(wheel,0),u))<1e-8
  meas=ex('inspect.measure',{'bodies':['Pinion','Wheel']})
  assert len(meas['bodies'])==2 and all(b['closed'] and b['volume_mm3']>0 for b in meas['bodies'])
  tree=ex('component.list',{'compact':True,'bodies':True}); comps={c['name']:c for c in tree['components']}
  assert 'Pinion' in comps and 'Wheel' in comps and not comps['Pinion']['occurrences'][0]['grounded'] and not comps['Wheel']['occurrences'][0]['grounded']
  fixture=[b for b in ex('document.inspect',{'bodies':'names'})['bodies'] if (b.get('name') if isinstance(b,dict) else b) in ('FixtureA','FixtureB','RevisionProbe')]
  assert len(fixture)==3
  ok('bound_commit',center=result['center_mm'],build_ms=round(build_ms,1),volumes=[round(b['volume_mm3'],3) for b in meas['bodies']])
  saved=os.path.join(td,'axis-binding.sc'); ex('file.save',{'path':saved})
  shot=os.path.join(td,'axis-binding.png')
  try:
   call('screenshot',{'path':shot,'width':1100,'height':800,'axes':False})
  except Exception as e: report['screenshot_warning']=str(e)[:300]
  ex('doc.open',{'path':saved}); meas2=ex('inspect.measure',{'bodies':['Pinion','Wheel']})
  assert len(meas2['bodies'])==2 and all(b['closed'] and b['volume_mm3']>0 for b in meas2['bodies'])
  tree2=ex('component.list',{'compact':True,'bodies':True}); comps2={c['name']:c for c in tree2['components']}
  wt=comps2['Wheel']['occurrences'][0]['transform']; assert close(wt[3][0],82.0,1e-6) and close(wt[3][1],20.0,1e-6) and close(wt[3][2],30.0,1e-6)
  joints2=ex('joint.list'); by_joint={j['name']:j for j in joints2['joints']}
  assert set(by_joint)=={'Pinion shaft','Wheel shaft'}
  assert all(j['type']=='revolute' and j['a']==0 for j in by_joint.values())
  [link]=joints2['links']; assert link['coupling']['type']=='gear'
  assert close(link['coupling']['ra'],24.0) and close(link['coupling']['rb'],48.0) and close(link['ratio'],-0.5)
  for name,matrix in [('Pinion shaft',pin),('Wheel shaft',wheel)]:
   j=by_joint[name]
   assert norm(sub(j['frame_a']['origin'],pos(matrix)))<1e-7
   assert norm(sub(j['frame_a']['z'],u))<1e-7
  driven=ex('joint.drive',{'joint':'Pinion shaft','value':15})
  assert driven['moved'] and not driven['errors'] and not driven['conflicts']
  after=ex('joint.list'); moved={j['name']:j for j in after['joints']}
  assert close(moved['Pinion shaft']['values'][0]['value'],15.0) and close(moved['Wheel shaft']['values'][0]['value'],-7.5)
  ok('save_reopen_placement_and_gear_kinematics')
  p.kill(); report['seconds']=round(time.time()-started,2); report['ok']=True; return report

if __name__=='__main__':
 try: print(json.dumps(run(sys.argv[1]),ensure_ascii=False,indent=2))
 except Exception as e:
  print(json.dumps({'ok':False,'error':str(e)},ensure_ascii=False,indent=2)); sys.exit(1)
