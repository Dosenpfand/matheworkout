{# Not escaped automatically: the name of this file does not end in .html. #}
<html><body>
<p>Hallo {{ name | escape_html }},</p>
<p>{{ teacher | escape_html }} hat auf matheworkout.at ein Konto für dich angelegt. Dort kannst du für die Mathematik-Matura üben.</p>
<p>Setz zuerst ein Passwort (der Link gilt 7 Tage):</p>
<p><a href="{{host}}/reset/{{resetToken}}">Passwort setzen</a></p>
<p>Danach meldest du dich mit {{ email | escape_html }} an.</p>
</body></html>
