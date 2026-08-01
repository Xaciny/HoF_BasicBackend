# House of Family — Basic Backend

Первый вертикальный срез API семейного дерева на Rust, Axum и PostgreSQL.

## Запуск

```bash
cp .env.example .env
docker compose up -d
cargo run
```

Миграции применяются автоматически при запуске. API доступен на `http://localhost:3000`.
Frontend по умолчанию разрешён через CORS с `http://localhost:3001`; адрес можно изменить
переменной `CORS_ORIGIN`.

## API

- `GET /health`
- `POST /api/v1/families` — `{ "name": "Семья Ивановых" }`
- `POST /api/v1/families/{family_id}/people`
- `POST /api/v1/families/{family_id}/relationships`
- `GET /api/v1/families/{family_id}/tree`

Пример человека:

```json
{
  "first_name": "Анна",
  "last_name": "Иванова",
  "birth_date": "1985-04-12",
  "death_date": null
}
```

Пример связи (в `parent_child` поля означают родителя и ребёнка):

```json
{
  "kind": "parent_child",
  "person_a_id": "UUID-РОДИТЕЛЯ",
  "person_b_id": "UUID-РЕБЁНКА"
}
```

Допустимые виды: `parent_child`, `partner`. API не допускает самоссылки, дубли связей,
людей из другой семьи и циклы в иерархии предков. Для `partner` порядок участников не важен.

## Границы первого среза

Аутентификация, роли, редактирование/удаление, события истории и S3-фотографии будут
добавлены следующими вертикальными срезами. До появления авторизации API следует считать
локальным development API и не публиковать в интернет.
