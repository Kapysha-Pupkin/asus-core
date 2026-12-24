"""Exercise the login hooks only, in a temporary project directory."""
from pathlib import Path
import subprocess
import tempfile

pkg = Path(__file__).parent

def hook(name, *args):
    script = (pkg / 'debian' / name).read_text()
    script = script[script.index('login=/etc/xdg/autostart/'):]
    script = script.replace('/etc/xdg/', './xdg/').replace('/usr/share/ayuz/', '"$PWD"/bundle/')
    assert '/etc/' not in script and '/usr/' not in script
    subprocess.run(['/bin/sh', '-eu', '-c', script, 'test', *args], cwd=temp, check=True)

with tempfile.TemporaryDirectory(dir='target') as temp:
    root = Path(temp)
    entry = root / 'xdg/autostart/de.guido.ayuz.desktop'
    template = root / 'bundle/ayuz-login.desktop'
    template.parent.mkdir()
    template.write_bytes((pkg / 'ayuz-login.desktop').read_bytes())
    assert 'Exec=/usr/bin/ayuz --hidden' in template.read_text()
    hook('postinst', 'configure', '1.1.12~ux3405ca38-1')
    assert not entry.is_symlink()
    hook('postinst', 'configure')
    assert entry.is_symlink() and entry.samefile(template)
    hook('postrm', 'upgrade')
    hook('postinst', 'configure', '1.1.12~ux3405ca39-1')
    assert entry.is_symlink() and entry.samefile(template)
    hook('postrm', 'remove')
    assert not entry.is_symlink()
    entry.write_text('custom')
    hook('postinst', 'configure', '')
    hook('postrm', 'purge')
    assert entry.read_text() == 'custom'
print('Login hook tests passed')
