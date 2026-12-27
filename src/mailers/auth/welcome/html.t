{# Not escaped automatically: the name of this file does not end in .html. #}
<html><body>
<p>Hallo {{ name | escape_html }},</p>
<p>willkommen bei matheworkout.at! Bitte bestätige deine E-Mail-Adresse:</p>
<p><a href="{{host}}/verify/{{verifyToken}}">E-Mail-Adresse bestätigen</a></p>
</body></html>
