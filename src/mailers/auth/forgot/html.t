{# Not escaped automatically: the name of this file does not end in .html. #}
<html><body>
<p>Hallo {{ name | escape_html }},</p>
<p>über diesen Link kannst du ein neues Passwort setzen (60 Minuten gültig):</p>
<p><a href="{{host}}/reset/{{resetToken}}">Neues Passwort setzen</a></p>
<p>Falls du das nicht angefordert hast, kannst du diese E-Mail ignorieren.</p>
</body></html>
