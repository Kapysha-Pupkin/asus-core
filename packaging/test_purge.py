"""Exercise only the asusd cleanup block against temporary fixtures."""
from pathlib import Path
import subprocess
import tempfile

source = (Path(__file__).parent / "debian/postrm").read_text()
block = source[source.index('if [ "$1" = purge ]; then'):source.index('\nfi\n')+4]
block = block.replace('/etc/ayuz-deep-after-10min', './sleep').replace('/etc/asusd', './asusd')
assert '/etc/' not in block and '/run/' not in block
with tempfile.TemporaryDirectory(dir='target') as temp:
    def run(action):
        subprocess.run(['/bin/sh', '-eu', '-c', block, 'test', action], cwd=temp, check=True)

    cfg = Path(temp) / 'asusd'
    cfg.mkdir()
    original = cfg / 'asusd.ron'
    original.write_text('settings')
    (cfg / 'aura_1234.ron').touch()
    other = cfg / 'other.ron'
    other.touch()
    (cfg / 'anime.ron').symlink_to('other.ron')
    for action in ['upgrade', 'remove']:
        run(action)
        assert original.read_text() == 'settings'
    run('purge')
    assert set(p.name for p in cfg.iterdir()) == {'other.ron', 'anime.ron'}
    cfg.rename(Path(temp) / 'shared')
    cfg.symlink_to('shared')
    original.touch()
    run('purge')
    assert original.exists()
    cfg.unlink()
    cfg.mkdir()
    original.touch()
    run('purge')
    assert not cfg.exists()
print('asusd removal tests passed')
