// Preserve all other extensions and the user's global extensions switch.
const {Gio} = imports.gi;
const settings = new Gio.Settings({schema_id: 'org.gnome.shell'});
const uuid = 'caerascape@timqtzy';
if (settings.get_boolean('disable-user-extensions'))
    throw new Error('Enable user extensions in GNOME Extensions first.');
const disabled = settings.get_strv('disabled-extensions');
if (disabled.includes(uuid) && !settings.set_strv('disabled-extensions', disabled.filter(x => x !== uuid)))
    throw new Error('GNOME refused to enable Caerascape.');
const enabled = settings.get_strv('enabled-extensions');
if (!enabled.includes(uuid) && !settings.set_strv('enabled-extensions', [...enabled, uuid]))
    throw new Error('GNOME extension settings are locked.');
Gio.Settings.sync();
