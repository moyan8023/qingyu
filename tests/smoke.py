"""Runs only on a private trial instance, loopback HTTPS. Never logs credentials."""
from pathlib import Path
import base64, hashlib, http.client, http.cookies, io, json, os, secrets, ssl
import subprocess, sys, tempfile, time, urllib.parse, zipfile


def certificate(root):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    from tools.setup import generate_cert
    crt, key, _ = generate_cert("127.0.0.1")
    (root / "server.crt").write_bytes(crt)
    (root / "server.key").write_bytes(key)


def exercise(root, exe):
    certificate(root)
    salt, password = os.urandom(24), secrets.token_hex(24)
    key = hashlib.pbkdf2_hmac('sha256',password.encode(),salt,600000)
    (root/'account.json').write_text(json.dumps({'Salt':base64.b64encode(salt).decode(),'Key':base64.b64encode(key).decode()}))
    import socket
    with socket.socket() as probe:
        probe.bind(('127.0.0.1',0))
        port=probe.getsockname()[1]
    host='127.0.0.1'
    origin='https://%s:%d'%(host,port)
    ctx=ssl.create_default_context(cafile=str(root/'server.crt'))
    cert=ssl.PEM_cert_to_DER_cert((root/'server.crt').read_text())
    def call(path,body=None,headers=None,method=None,expect=200,jar=None):
        h={'Origin':origin}
        if jar is not None:
            h['Cookie']='; '.join(k+'='+v for k,v in jar.items())
        if isinstance(body,dict):
            body=json.dumps(body).encode()
            h['Content-Type']='application/json'
        h.update(headers or {})
        conn=http.client.HTTPSConnection(host,port,context=ctx,timeout=25)
        try:
            conn.connect()
            assert conn.sock.getpeercert(True)==cert
            conn.request(method or ('GET' if body is None else 'POST'),path,body,headers=h)
            r=conn.getresponse()
            payload=r.read()
            assert r.status==expect,(path.split('?')[0],r.status,expect,payload[:90] if r.status>=400 else '')
            if jar is not None:
                for k,v in r.getheaders():
                    if k.lower()=='set-cookie':
                        c=http.cookies.SimpleCookie(v)
                        for name,m in c.items():
                            assert m['secure'] and m['httponly']
                            jar[name]=m.value
            if payload and r.getheader('Content-Type','').startswith('application/json'):
                return json.loads(payload)
            return payload
        finally:
            conn.close()
    child=subprocess.Popen([str(exe),'-trial','-data',str(root),'-port',str(port)])
    try:
        for _ in range(50):
            if child.poll() is not None:
                raise RuntimeError('trial process exited')
            try:
                assert call('/api/session')=={'setup':False,'authenticated':False}
                break
            except ConnectionRefusedError:
                time.sleep(.1)
        assert b'gallery.js' in call('/')
        assert b'galManage' in call('/gallery.js')
        for path in ['data','jobs','files','maintenance','package']:
            call('/api/'+path,expect=401)
        call('/api/login',{},headers={'Origin':'https://example.invalid'},expect=403)
        a,b={},{}
        # Match the ID and metadata path produced by an existing 0.3 browser.
        a['qyDevice']='a'*26
        for jar in (a,b):
            call('/api/login',{'setup':False,'password':password},jar=jar)
            assert call('/api/session',jar=jar)['authenticated']
        assert a['qyDevice']!=b['qyDevice']
        def api(p,body=None,**kw):
            return call('/api/'+p,body,jar=a,**kw)
        data=api('data')
        assert 'Rust' in data['data']['Version']
        assert api('files')['ID']==hashlib.sha256(b'a'*26).hexdigest()[:16]
        assert api('files')['ID']!=call('/api/files',jar=b)['ID']
        api('jobs',{'Action':'import','Name':'bad.sh','Source':'foo'},expect=400)
        print('auth, assets, data ok',data['data']['RSS'])
        assert api('maintenance',{'Action':'status'})['state']=='manual'
        api('maintenance',{'Action':'stop'},expect=403)
        for lang,source in [('py','import os;print(os.getuid())'),('js','console.log(process.getuid())')]:
            item=api('jobs',{'Action':'import','Name':'smoke.'+lang,'Source':source,'ID':''})[0]
            def job(act,**params):
                return api('jobs',dict(Action=act,ID=item['ID'],**params))
            assert not item['Enabled']
            assert job('info')['source']==source
            assert job('schedule',Cron='*/5 * * * *')[0]['Cron']
            job('schedule',Cron='')
            job('enable',Enabled=True)
            if (sys.platform=='linux' and os.getuid()==0 and data['available']>=72*1024
                    and all(Path('/usr/local/bin',v).exists() for v in ('python3','node'))):
                job('run')
                for _ in range(60):
                    result=job('info')['item']
                    if result['Status']!='运行中':break
                    time.sleep(.2)
                assert result['Status']=='成功' and result['Output'].strip()=='60510', (lang,result['Status'],result['Output'][:120])
                print(lang,'run uid passed')
            job('enable',Enabled=False)
            assert job('delete')==[]
        print('jobs ok')
        assert api('files',{'Label':'sample'})['Label']=='sample'
        blob=os.urandom(2097275)
        k1=secrets.token_hex(16)
        k2=secrets.token_hex(16)
        def send(k,f,pos,chunk,probe=0):
            query=urllib.parse.urlencode(dict(name='中文 video.mp4',size=len(f),offset=pos,key=k,probe=probe))
            return api('upload?'+query,chunk)['offset']
        assert send(k1,blob,0,b'',1)==0
        assert send(k1,blob,0,blob[:2097152])==2097152
        assert send(k1,blob,0,b'',1)==2097152
        assert send(k1,blob,2097152,blob[2097152:])==len(blob)
        assert send(k2,b'sample',0,b'sample')==6
        f=api('files')
        assert len(f['Files'])==2 and f['Label']=='sample'
        assert api('preview?key='+k1,headers={'Range':'bytes=56-231'},expect=206)==blob[56:232]
        assert api('download?key='+k1)==blob
        assert api('thumb?key='+k1,expect=204)==b''
        api('thumb?key='+k1,b'broken',expect=400)
        api('preview?key='+k1,headers={'Range':'bytes=3000000-'},expect=416)
        if sys.platform=='linux':
            # A different path with the same size must not be read through a symlink.
            ref=next(entry for entry in f['Files'] if entry['Key']==k2)
            saved=root/'test-Y'/f['ID']/ref['Category']/ref['File']
            target=root/'outside.dat'
            saved.rename(target)
            saved.symlink_to(target)
            api('download?key='+k2,expect=404)
            saved.unlink()
            target.rename(saved)
        path='package?items=0.'+k1+',0.'+k2
        call('/api/'+path,jar=b,expect=404)
        call('/api/preview?key='+k1,jar=b,expect=404)
        api('preview?key=../other',expect=404)
        assert not api(path,method='HEAD')
        with zipfile.ZipFile(io.BytesIO(api(path))) as z:
            assert z.testzip() is None
            assert z.read('中文 video.mp4')==blob and z.read('中文 video (2).mp4')==b'sample'
        print('resumable uploads, range, duplicate ZIP, device isolation ok')
        # Simulate independent SMB clients writing in each drive, using the trial roots only.
        def library(jar=a, **kw):
            return call('/api/library',kw,jar=jar)
        def ref(item):
            return 'page='+item['Page']+'&key='+item['Key']
        dev=f['ID']
        initial=library(refresh=True)
        assert initial['Total']==2 and all(v['Name']=='中文 video.mp4' for v in initial['Files'])
        private=root/'test-Z'/dev/'照片'/'嵌套 相册'
        shared=root/'test-Y'/'共享'/'家用电脑'/'2026'
        hidden=root/'test-Z'/'unrelated'
        for d in [private,shared,hidden]:
            d.mkdir(parents=True,exist_ok=True)
        (hidden/'outside.jpg').write_bytes(b'ignored')
        (private/'private.png').write_bytes(b'private')
        (shared/'file.tmp').write_bytes(b'temp')
        (shared/'.qy-fake.part').write_bytes(b'incomplete')
        pub=shared/'中文 video.mp4'
        pub.write_bytes(b'shared camera data')
        os.utime(pub,(1704096000,1704096000))
        if sys.platform=='linux':
            (shared/'forbidden.mp4').symlink_to(hidden/'outside.jpg')
            (shared/'escape').symlink_to(private)
        assert library()['Total']==2
        data=library(refresh=True)
        assert data['Total']==4 and library(jar=b)['Total']==1
        mine=library(scope='mine',category='照片')['Files'][0]
        common=library(scope='shared',day='2024-01-01')['Files'][0]
        assert library(folder='SY:家用电脑/2026')['Total']==1
        assert library(oldest=True)['Files'][0]['Key']==common['Key']
        assert api('download?'+ref(mine))==b'private'
        call('/api/download?'+ref(mine),jar=b,expect=404)
        call('/api/thumb?'+ref(mine),jar=b,expect=404)
        assert call('/api/preview?'+ref(common),jar=b,headers={'Range':'bytes=0-5'},expect=206)==b'shared'
        pack='package?items='+','.join(x['Page']+'.'+x['Key'] for x in (mine,common))
        call('/api/'+pack,jar=b,expect=404)
        with zipfile.ZipFile(io.BytesIO(api(pack))) as z:
            assert z.testzip() is None and z.read('private.png')==b'private' and z.read('中文 video.mp4')==pub.read_bytes()
        pub.write_bytes(b'updated camera now')
        api('download?'+ref(common),expect=404)
        changed=library(refresh=True,scope='shared')['Files'][0]
        assert changed['Key']!=common['Key'] and api('download?'+ref(changed))==b'updated camera now'
        pub.rename(shared/'renamed.mp4')
        assert library(jar=b,refresh=True)['Files'][0]['Name']=='renamed.mp4'
        (shared/'renamed.mp4').unlink()
        assert library(refresh=True,scope='shared')['Total']==0 and library(jar=b)['Total']==0
        publickey=secrets.token_hex(16)
        q=urllib.parse.urlencode(dict(name='共享测试.txt',key=publickey,size=6,offset=0,shared=1))
        assert api('upload?'+q,b'public')['offset']==6
        public=library(jar=b)['Files'][0]
        assert public['Name']=='共享测试.txt' and public['Shared']
        assert (root/'test-Y'/'共享'/public['Directory']/public['File']).read_bytes()==b'public'
        assert call('/api/download?'+ref(public),jar=b)==b'public'
        assert library(scope='设备-'+dev[8:],refresh=True)['Total']==1
        assert library(refresh=True)['Total']==4
        assert library()['Total']==4
        print('SMB import, date, nested folders, shared upload, update, rename, remove, isolation, mixed ZIP ok')
        if os.getenv('QY_EXTRA_TESTS'):
            for i in range(63):
                assert send(secrets.token_hex(16),b'x',0,b'x')==1
            assert api('files')['Older']==1
            assert len(api('files?page=1')['Files'])==33
            api('download?key='+k1,expect=404)
            assert api('download?page=1&key='+k1)==blob
            call('/api/download?page=1&key='+k1,jar=b,expect=404)
            pg=library()
            assert pg['Total']==67 and len(pg['Files'])==48
            more=library(cursor=pg['Cursor'])
            assert len(more['Files'])==19 and not more['Cursor']
            assert len({v['Key'] for v in pg['Files']+more['Files']})==67
            print('paging across 65 uploads and 67 catalog records ok')
        api('logout',{})
        api('data',expect=401)
        print('OK')
    finally:
        child.terminate()
        child.wait(10)


if __name__=='__main__':
    with tempfile.TemporaryDirectory(prefix='qingyu-test-') as folder:
        exercise(Path(folder),Path(sys.argv[1]).resolve())
